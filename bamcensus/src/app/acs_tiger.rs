use crate::error::{BamcensusError, JoinError};
use crate::model::acs_tiger_row::AcsTigerRow;
use bamcensus_acs::api::{acs_api, variables_api};
use bamcensus_acs::model::{AcsApiQueryParams, AcsGeoidQuery, AcsType, AcsValue};
use bamcensus_core::model::identifier::{
    GeoIdentifier, GeoIdentifierType, GeoidType, HasGeoIdentifierType,
};
use bamcensus_core::model::spatial::RegionFilter;
use bamcensus_core::ops::http::RetryClient;
use bamcensus_tiger::model::{TigerFeature, TigerResourceBuilder};
use bamcensus_tiger::ops::{spatial_resolver, tiger_api};
use bamcensus_tiger::TigerError;
use geo::Geometry;
use itertools::Itertools;
use serde::{Deserialize, Serialize};

pub struct AcsTigerResponse {
    pub join_dataset: Vec<AcsTigerRow>,
    pub tiger_errors: Vec<TigerError>,
    pub join_errors: Vec<JoinError>,
}

/// Parameters for querying ACS by geographic identifiers or a polygonal region.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct AcsRegionQueryParams {
    /// Optional ACS API base URL; defaults to the Census API.
    pub base_url: Option<String>,
    /// ACS and TIGER vintage.
    pub year: u64,
    pub acs_type: AcsType,
    /// ACS variable names.
    pub acs_get_query: Vec<String>,
    pub region: RegionFilter,
    /// Required for polygon queries. For explicit identifiers this is the ACS wildcard level.
    pub output_resolution: Option<GeoIdentifierType>,
    pub acs_token: Option<String>,
    /// Retain all TIGER/Line DBF attributes on each joined row.
    #[serde(default)]
    pub keep_tiger_fields: bool,
}

/// runs a query to ACS. the result will include a list of geographic identifiers alongside
/// ACS data. all identifiers are used to run a set of downloads from the TIGER/Lines
/// datasets. the geometries from TIGER are combined with the ACS data producing
/// AcsTigerRows.
///
/// # Example
///
/// ```no_run
/// use bamcensus::app::acs_tiger;
/// use bamcensus_acs::model::{AcsApiQueryParams, AcsGeoidQuery, AcsType};
/// use bamcensus_core::model::identifier::{fips, GeoIdentifier, GeoIdentifierType, Geoid};
///
/// let year = 2020;
/// let acs_type = AcsType::FiveYear;
/// let acs_get_query = vec![String::from("NAME"), String::from("B01001_001E")];
/// let geoid = GeoIdentifier::from(Geoid::State(fips::State(8)));
/// let wildcard = Some(GeoIdentifierType::County);
///
/// let acs_geoid_query = AcsGeoidQuery::new(Some(geoid), wildcard).unwrap();
/// let query_params = AcsApiQueryParams::new(
///     None,
///     year,
///     acs_type,
///     acs_get_query,
///     acs_geoid_query,
///     None,
/// );
/// # tokio_test::block_on(async {
/// let res = acs_tiger::run(&query_params).await.unwrap();
/// println!(
///     "found {} responses, {}/{} errors",
///     res.join_dataset.len(),
///     res.tiger_errors.len(),
///     res.join_errors.len(),
/// );
/// for row in res.join_dataset.into_iter() {
///     println!("{}", row)
/// }
/// # })
/// ```
pub async fn run(query: &AcsApiQueryParams) -> Result<AcsTigerResponse, BamcensusError> {
    run_batch(std::slice::from_ref(query)).await
}

/// Run a single query using the supplied client for both ACS and TIGER requests.
pub async fn run_with_client(
    client: &RetryClient,
    query: &AcsApiQueryParams,
) -> Result<AcsTigerResponse, BamcensusError> {
    run_batch_with_client(client, std::slice::from_ref(query)).await
}

pub async fn run_batch(queries: &[AcsApiQueryParams]) -> Result<AcsTigerResponse, BamcensusError> {
    let client = RetryClient::default();
    run_batch_with_client(&client, queries).await
}

/// Run a batch using the supplied client for all ACS and TIGER requests.
pub async fn run_batch_with_client(
    client: &RetryClient,
    queries: &[AcsApiQueryParams],
) -> Result<AcsTigerResponse, BamcensusError> {
    run_batch_with_options(client, queries, false).await
}

/// Run a batch using the supplied client, optionally retaining all TIGER/Line DBF attributes.
pub async fn run_batch_with_options(
    client: &RetryClient,
    queries: &[AcsApiQueryParams],
    keep_tiger_fields: bool,
) -> Result<AcsTigerResponse, BamcensusError> {
    // todo: run tiger downloads for all requested years
    let year = match &queries.iter().map(|q| q.year).unique().collect_vec()[..] {
        [one_year] => Ok(*one_year),
        years => Err(BamcensusError::UnsupportedQuery(format!(
            "acs.run_batch with queries should be run with one matching year for optimal geometry downloads, but found the following years: [{}]",
            years.iter().map(|y| format!("{y}")).join(",")
        ))),
    }?;

    let acs_rows = acs_api::batch_run(client, queries).await?;

    // execute TIGER/Lines downloads
    let tiger_uri_builder = TigerResourceBuilder::new(year)?;
    let geoids = &acs_rows.iter().map(|(geoid, _)| geoid).collect_vec();
    let tiger_response =
        tiger_api::run_with_options(client, &tiger_uri_builder, geoids, keep_tiger_fields).await?;

    type NestedResult = (Vec<Vec<TigerFeature>>, Vec<TigerError>);
    let (tiger_features_nested, tiger_errors): NestedResult =
        tiger_response.into_iter().partition_result();

    finish_feature_response(acs_rows, tiger_features_nested, tiger_errors)
}

/// Query ACS for an explicit GEOID selection or for whole geographies matching
/// a polygon. Polygon queries require an output resolution other than block.
///
/// The returned values cover each selected geography in full, not only the
/// portion inside the polygon. TIGER spatial calculations are planar; see
/// [`spatial_resolver::resolve_polygon`] for their CRS and geometry requirements.
pub async fn run_region(params: &AcsRegionQueryParams) -> Result<AcsTigerResponse, BamcensusError> {
    let client = RetryClient::default();
    run_region_with_client(&client, params).await
}

/// Query a region using the supplied client for ACS and TIGER, including
/// polygon resolution. Configure it with [`RetryClient::builder`].
pub async fn run_region_with_client(
    client: &RetryClient,
    params: &AcsRegionQueryParams,
) -> Result<AcsTigerResponse, BamcensusError> {
    match &params.region {
        RegionFilter::GeoIdentifiers(geoids) => {
            let queries = if geoids.is_empty() {
                vec![AcsGeoidQuery::new(None, params.output_resolution)?]
            } else {
                geoids
                    .iter()
                    .map(|geoid| AcsGeoidQuery::new(Some(geoid.clone()), params.output_resolution))
                    .collect::<Result<Vec<_>, _>>()?
            };
            run_batch_with_options(
                client,
                &acs_query_params(params, queries),
                params.keep_tiger_fields,
            )
            .await
        }
        RegionFilter::Geometry {
            geometry,
            predicate,
        } => {
            let target = params.output_resolution.ok_or_else(|| {
                BamcensusError::UnsupportedQuery(
                    "polygon ACS queries require an output resolution".to_string(),
                )
            })?;
            if target == GeoIdentifierType::Block {
                return Err(BamcensusError::UnsupportedQuery(
                    "ACS does not support block-level queries".to_string(),
                ));
            }
            let registry = variables_api::load_or_fetch_variables(
                client,
                params.base_url.as_deref(),
                params.year,
                params.acs_type,
            )
            .await?;
            registry.validate(&params.acs_get_query)?;
            let builder = TigerResourceBuilder::new(params.year)?;
            let mut resolved = spatial_resolver::resolve_polygon_with_options(
                client,
                &builder,
                geometry,
                target,
                *predicate,
                None,
                params.keep_tiger_fields,
            )
            .await?;
            if resolved.matched_geometries.is_empty() {
                return finish_feature_response(Vec::new(), Vec::new(), Vec::new());
            }
            let queries = spatial_acs_queries(target, &resolved.matched_geometries)?;
            let rows = acs_api::batch_run(client, &acs_query_params(params, queries)).await?;
            let rows = crate::ops::join::filter_to_geometries(rows, &resolved.matched_geometries);
            let features = resolved
                .matched_geometries
                .into_iter()
                .map(|(geoid, geometry)| {
                    let attributes = resolved.matched_attributes.remove(&geoid);
                    TigerFeature {
                        geoid,
                        geometry,
                        attributes,
                    }
                })
                .collect();
            finish_feature_response(rows, vec![features], Vec::new())
        }
    }
}

fn acs_query_params(
    params: &AcsRegionQueryParams,
    queries: Vec<AcsGeoidQuery>,
) -> Vec<AcsApiQueryParams> {
    queries
        .into_iter()
        .map(|query| {
            AcsApiQueryParams::new(
                params.base_url.clone(),
                params.year,
                params.acs_type,
                params.acs_get_query.clone(),
                query,
                params.acs_token.clone(),
            )
        })
        .collect()
}

fn spatial_acs_queries(
    target: GeoIdentifierType,
    geometries: &[(GeoIdentifier, Geometry<f64>)],
) -> Result<Vec<AcsGeoidQuery>, BamcensusError> {
    if matches!(
        target,
        GeoIdentifierType::UrbanArea
            | GeoIdentifierType::Cbsa
            | GeoIdentifierType::Csa
            | GeoIdentifierType::Zcta
    ) {
        return Ok(vec![AcsGeoidQuery::new(None, Some(target))?]);
    }

    let target_geoid_type = GeoidType::try_from(target)?;
    let parents = geometries
        .iter()
        .map(|(id, _)| {
            if id.geo_identifier_type() != target {
                return Err(BamcensusError::UnsupportedQuery(format!(
                    "expected {target} geometry, found {}",
                    id.geo_identifier_type()
                )));
            }
            let geoid = id.as_geoid().ok_or_else(|| {
                BamcensusError::UnsupportedQuery(format!(
                    "expected hierarchical Geoid for {target}, found {id}"
                ))
            })?;
            match target_geoid_type {
                GeoidType::State => Ok(geoid.clone()),
                GeoidType::County | GeoidType::Place => Ok(geoid.to_state()),
                GeoidType::CountySubdivision | GeoidType::CensusTract | GeoidType::BlockGroup => {
                    Ok(geoid.to_county()?)
                }
                GeoidType::Block => Err(BamcensusError::UnsupportedQuery(
                    "ACS does not support block-level queries".to_string(),
                )),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    parents
        .into_iter()
        .unique()
        .map(|parent| {
            let wildcard = if target == GeoIdentifierType::State {
                None
            } else {
                Some(target)
            };
            Ok(AcsGeoidQuery::new(
                Some(GeoIdentifier::from(parent)),
                wildcard,
            )?)
        })
        .collect()
}

#[cfg(test)]
fn finish_response(
    acs_rows: Vec<(GeoIdentifier, Vec<AcsValue>)>,
    tiger_rows_nested: Vec<Vec<(GeoIdentifier, Geometry<f64>)>>,
    tiger_errors: Vec<TigerError>,
) -> Result<AcsTigerResponse, BamcensusError> {
    let features = tiger_rows_nested
        .into_iter()
        .map(|group| {
            group
                .into_iter()
                .map(|(geoid, geometry)| TigerFeature {
                    geoid,
                    geometry,
                    attributes: None,
                })
                .collect()
        })
        .collect();
    finish_feature_response(acs_rows, features, tiger_errors)
}

fn finish_feature_response(
    acs_rows: Vec<(GeoIdentifier, Vec<AcsValue>)>,
    tiger_features_nested: Vec<Vec<TigerFeature>>,
    tiger_errors: Vec<TigerError>,
) -> Result<AcsTigerResponse, BamcensusError> {
    let (join_dataset, join_errors) =
        crate::ops::join::dataset_with_features(acs_rows, tiger_features_nested)?;
    let output_dataset = join_dataset
        .into_iter()
        .flat_map(|(geoid, geometry, tiger_attributes, acs_values)| {
            acs_values.into_iter().map(move |acs_value| {
                AcsTigerRow::new(geoid.clone(), acs_value, geometry.clone())
                    .with_tiger_attributes(tiger_attributes.clone())
            })
        })
        .collect_vec();

    let result = AcsTigerResponse {
        join_dataset: output_dataset,
        tiger_errors,
        join_errors,
    };
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamcensus_core::model::spatial::SpatialPredicate;
    use geo::{polygon, Geometry};

    fn geometries(ids: &[&str]) -> Vec<(GeoIdentifier, Geometry<f64>)> {
        ids.iter()
            .map(|id| {
                (
                    GeoIdentifier::try_from(*id).unwrap(),
                    Geometry::Polygon(polygon![(x: 0.0, y: 0.0), (x: 1.0, y: 0.0), (x: 0.0, y: 1.0), (x: 0.0, y: 0.0)]),
                )
            })
            .collect()
    }

    #[test]
    fn spatial_queries_use_appropriate_parents_without_duplicates() {
        let cases = [
            (GeoIdentifierType::State, vec!["08"], vec!["&for=state:08"]),
            (
                GeoIdentifierType::County,
                vec!["08031", "08059"],
                vec!["&for=county:*&in=state:08"],
            ),
            (
                GeoIdentifierType::Place,
                vec!["0812345", "0854321"],
                vec!["&for=place:*&in=state:08"],
            ),
            (
                GeoIdentifierType::CountySubdivision,
                vec!["0803112345"],
                vec!["&for=county%20subdivision:*&in=state:08&in=county:031"],
            ),
            (
                GeoIdentifierType::CensusTract,
                vec!["08031000100", "08031000200", "08059000100"],
                vec![
                    "&for=tract:*&in=state:08&in=county:031",
                    "&for=tract:*&in=state:08&in=county:059",
                ],
            ),
            (
                GeoIdentifierType::BlockGroup,
                vec!["080310001001"],
                vec!["&for=block%20group:*&in=state:08&in=county:031&in=tract:*"],
            ),
            (
                GeoIdentifierType::UrbanArea,
                vec!["urban_area=23527"],
                vec!["&for=urban%20area:*"],
            ),
            (
                GeoIdentifierType::Cbsa,
                vec!["cbsa=19740"],
                vec!["&for=metropolitan%20statistical%20area/micropolitan%20statistical%20area:*"],
            ),
        ];
        for (target, ids, expected) in cases {
            let queries = spatial_acs_queries(target, &geometries(&ids)).unwrap();
            assert_eq!(
                queries
                    .iter()
                    .map(AcsGeoidQuery::to_query_key)
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn filtered_acs_values_join_only_matching_geometries() {
        let geometry = geometries(&["08031000100"]);
        let value = |name: &str, value: &str| AcsValue::new(name.to_string(), value.into());
        let rows = vec![
            (
                GeoIdentifier::try_from("08031000100").unwrap(),
                vec![value("NAME", "selected"), value("B01001_001E", "10")],
            ),
            (
                GeoIdentifier::try_from("08031000200").unwrap(),
                vec![value("NAME", "excluded")],
            ),
        ];
        let rows = crate::ops::join::filter_to_geometries(rows, &geometry);
        let result = finish_response(rows, vec![geometry], vec![]).unwrap();
        assert_eq!(result.join_dataset.len(), 2);
        assert!(result
            .join_dataset
            .iter()
            .all(|row| row.geoid == GeoIdentifier::try_from("08031000100").unwrap()));
        assert_eq!(result.join_dataset[0].acs_value.value, "selected");
        assert_eq!(result.join_dataset[1].acs_value.value, "10");
        assert!(result.join_errors.is_empty());
        assert!(result.tiger_errors.is_empty());
    }

    #[tokio::test]
    async fn rejects_invalid_polygon_acs_resolution_before_download() {
        let region = RegionFilter::new_geometry(
            geometries(&["08"]).remove(0).1,
            SpatialPredicate::Intersects,
        )
        .unwrap();
        let mut params = AcsRegionQueryParams {
            base_url: None,
            year: 2020,
            acs_type: AcsType::FiveYear,
            acs_get_query: vec!["NAME".to_string()],
            region,
            output_resolution: None,
            acs_token: None,
            keep_tiger_fields: false,
        };
        assert!(run_region(&params)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("require an output resolution"));
        params.output_resolution = Some(GeoIdentifierType::Block);
        assert!(run_region(&params)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("block"));
    }
}
