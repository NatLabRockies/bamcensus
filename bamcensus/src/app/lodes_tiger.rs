use crate::error::{BamcensusError, JoinError};
use crate::model::lodes_od_tiger_row::LodesOdTigerRow;
use crate::model::lodes_wac_tiger_row::LodesWacTigerRow;
use crate::model::od_join::OdJoin;
use bamcensus_core::model::identifier::{GeoIdentifier, Geoid, GeoidType};
use bamcensus_core::model::spatial::RegionFilter;
use bamcensus_core::ops::http::RetryClient;
use bamcensus_lehd::api::lodes_api;
use bamcensus_lehd::model::{
    ChecksumPolicy, FallbackPolicy, LodesDataset, LodesEdition, LodesQuery, OdJobSegment, OdRecord,
    WacSegment, WacValue,
};
use bamcensus_lehd::LehdError;
use bamcensus_tiger::model::{TigerFeature, TigerResourceBuilder};
use bamcensus_tiger::ops::{spatial_resolver, tiger_api};
use bamcensus_tiger::TigerError;
use geo::Geometry;
use itertools::Itertools;
use serde::{Serialize, Serializer};
use std::collections::{BTreeMap, HashSet};

fn serialize_display_vec<T: std::fmt::Display, S: Serializer>(
    values: &[T],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(values.iter().map(ToString::to_string))
}

#[derive(Serialize)]
pub struct LodesTigerResponse {
    pub join_dataset: Vec<LodesWacTigerRow>,
    #[serde(serialize_with = "serialize_display_vec")]
    pub tiger_errors: Vec<TigerError>,
    pub join_errors: Vec<JoinError>,
    /// Successful LODES source years keyed by two-digit state FIPS; skipped states are omitted.
    #[serde(default)]
    pub selected_years: BTreeMap<String, u64>,
}

#[derive(Serialize)]
pub struct LodesOdTigerResponse {
    pub join_dataset: Vec<LodesOdTigerRow>,
    #[serde(serialize_with = "serialize_display_vec")]
    pub tiger_errors: Vec<TigerError>,
    pub join_errors: Vec<JoinError>,
    /// Successful LODES source years keyed by two-digit workplace state FIPS; skipped states are omitted.
    #[serde(default)]
    pub selected_years: BTreeMap<String, u64>,
}

/// runs a LODES WAC query combined with TIGER geography data. the result will include a list of
/// GEOIDs alongside LODES workplace characteristics (WAC) data. all GEOIDs are used to run a set
/// of downloads from both the LODES dataset and TIGER/Lines datasets. the geometries from TIGER
/// are combined with the LODES WAC data producing LodesWacTigerRows.
///
/// # Arguments
///
/// * `geoids` - List of GEOIDs to query; if empty, all states are used
/// * `agg_geoid_type` - Optional aggregation level for output
/// * `wac_segments` - WAC segments to retrieve from LODES
/// * `dataset` - LODES dataset specification (year, edition, job type, segment)
/// * `fallback_policy` - Fallback policy for handling unavailable state/year combinations
///
/// # Fallback Policy
///
/// When LODES data for a requested state/year is unavailable (404 Not Found), the fallback_policy
/// determines fallback behavior:
///
/// - `FallbackPolicy::FailAlways` - Fail immediately if year is unavailable (default)
/// - `FallbackPolicy::TryPreviousYears(n)` - Try N earlier years before failing
/// - `FallbackPolicy::TryNextYears(n)` - Try N later years before failing
/// - `FallbackPolicy::BiDirectional { past: n, future: m }` - Try N earlier or M later years
///
/// # Example
///
/// ```no_run
/// use bamcensus::app::lodes_tiger::run;
/// use bamcensus_lehd::model::{LodesDataset, LodesEdition, LodesJobType, FallbackPolicy, WacSegment, WorkplaceSegment};
/// use bamcensus_core::model::identifier::Geoid;
/// use bamcensus_core::model::identifier::GeoidType;
///
/// let geoids = vec![Geoid::try_from("08").unwrap()];
/// let wildcard = Some(GeoidType::County);
/// let wac_segments = vec![WacSegment::C000];
/// let dataset = LodesDataset::WAC {
///     edition: LodesEdition::Lodes8,
///     job_type: LodesJobType::JT00,
///     segment: WorkplaceSegment::S000,
///     year: 2020,
/// };
/// let fallback_policy = FallbackPolicy::TryPreviousYears(2);
///
/// # tokio_test::block_on(async {
///     let res = run(&geoids, &wildcard, &wac_segments, &dataset, fallback_policy).await.unwrap();
///     println!(
///         "found {} responses, {} errors",
///         res.join_dataset.len(),
///         res.tiger_errors.len() + res.join_errors.len(),
///     );
///     for row in res.join_dataset.into_iter() {
///         println!("{}", row)
///     }
/// # })
///
/// ```
pub async fn run(
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
) -> Result<LodesTigerResponse, BamcensusError> {
    let client = RetryClient::default();
    run_with_client(
        &client,
        geoids,
        agg_geoid_type,
        wac_segments,
        dataset,
        fallback_policy,
    )
    .await
}

/// Run a GEOID query using the supplied client for all LODES and TIGER requests.
/// HTTP retries are independent of the unavailable-year fallback policy.
pub async fn run_with_client(
    client: &RetryClient,
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
) -> Result<LodesTigerResponse, BamcensusError> {
    run_with_options(
        client,
        geoids,
        agg_geoid_type,
        wac_segments,
        dataset,
        fallback_policy,
        false,
    )
    .await
}

/// Run a GEOID query using the supplied client, optionally retaining all TIGER/Line DBF attributes.
pub async fn run_with_options(
    client: &RetryClient,
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
) -> Result<LodesTigerResponse, BamcensusError> {
    run_with_checksum_policy(
        client,
        geoids,
        agg_geoid_type,
        wac_segments,
        dataset,
        fallback_policy,
        keep_tiger_fields,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Run a GEOID query using the supplied client with explicit TIGER field retention and
/// LODES checksum verification policy.
#[allow(clippy::too_many_arguments)]
pub async fn run_with_checksum_policy(
    client: &RetryClient,
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesTigerResponse, BamcensusError> {
    if matches!(dataset, LodesDataset::OD { .. }) {
        return Err(BamcensusError::UnsupportedQuery(
            "use run_od_with_options for LODES OD datasets".to_string(),
        ));
    }
    if checksum_policy.is_strict() && !dataset.edition().supports_checksums() {
        return Err(LehdError::UnsupportedChecksums {
            edition: dataset.edition(),
        }
        .into());
    }
    if let LodesDataset::RAC { edition, .. } = dataset {
        if *edition != LodesEdition::Lodes8 {
            return Err(BamcensusError::UnsupportedQuery(format!(
                "LODES RAC currently supports LODES8 only, got {edition}"
            )));
        }
    }

    // input: i have a set of geoids that describe a region. i want to download
    // lodes data and aggregate it to some GeoidType.
    // use the LODES dataset argument to build URIs for all LODES downloads
    // if the user did not provide geoids, use all states
    let filter_geoids = match geoids.len() {
        0 => Geoid::all_states(),
        _ => geoids.to_vec(),
    };
    let state_geoids = filter_geoids
        .iter()
        .map(|g| g.to_state())
        .unique()
        .collect_vec();
    let lodes_queries = state_geoids
        .iter()
        .map(|geoid| dataset.create_query(geoid))
        .collect::<Result<Vec<_>, _>>()?;

    let agg_fn = bamcensus_core::ops::agg::NumericAggregation::Sum;
    let agg = agg_geoid_type.map(|g| (g, agg_fn));

    // execute LODES downloads with fallback policy
    let lodes_response = match dataset {
        LodesDataset::WAC { .. } => {
            lodes_api::run_wac_with_options(
                client,
                &lodes_queries,
                wac_segments,
                agg,
                fallback_policy,
                checksum_policy,
            )
            .await?
        }
        LodesDataset::RAC { .. } => {
            lodes_api::run_rac_with_options(
                client,
                &lodes_queries,
                wac_segments,
                agg,
                fallback_policy,
                checksum_policy,
            )
            .await?
        }
        LodesDataset::OD { .. } => unreachable!(),
    };

    // filter result. LODES collects by State. here we only accept rows that match
    // the input geoids or where the input geoids are the (FIPS hierarchical) parent.
    let lodes_filtered = filter_rows_by_geoids(lodes_response.rows, &filter_geoids);

    // execute TIGER/Lines downloads selecting a data vintage based on the LODES edition chosen
    let tiger_year = dataset.tiger_year();
    let tiger_uri_builder = TigerResourceBuilder::new(tiger_year)?;
    let lodes_geoids = lodes_filtered
        .iter()
        .map(|(geoid, _)| GeoIdentifier::from(geoid.clone()))
        .collect_vec();
    let lodes_geoid_refs = lodes_geoids.iter().collect_vec();
    let tiger_response = tiger_api::run_with_options(
        client,
        &tiger_uri_builder,
        &lodes_geoid_refs,
        keep_tiger_fields,
    )
    .await?;

    type NestedResult = (Vec<Vec<TigerFeature>>, Vec<TigerError>);
    let (tiger_features_nested, tiger_errors): NestedResult =
        tiger_response.into_iter().partition_result();

    finish_feature_response(
        lodes_filtered
            .into_iter()
            .map(|(g, v)| (GeoIdentifier::from(g), v))
            .collect(),
        tiger_features_nested,
        tiger_errors,
        lodes_response.selected_years,
    )
}

/// Run a LODES WAC query for explicit GEOIDs or a polygonal region.
///
/// Polygon selection applies at the output resolution (block by default).
/// Aggregated values include all blocks in each selected geography; they are
/// not clipped or weighted by the polygon. Place and county subdivision
/// aggregation are not supported. Territories bamcensus cannot query are
/// omitted and reported in `tiger_errors`. Resolver archive errors fail the query.
pub async fn run_region(
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
) -> Result<LodesTigerResponse, BamcensusError> {
    let client = RetryClient::default();
    run_region_with_client(
        &client,
        region,
        agg_geoid_type,
        wac_segments,
        dataset,
        fallback_policy,
    )
    .await
}

/// Query a region using the supplied client for LODES and TIGER, including
/// polygon resolution. Configure it with [`RetryClient::builder`].
pub async fn run_region_with_client(
    client: &RetryClient,
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
) -> Result<LodesTigerResponse, BamcensusError> {
    run_region_with_options(
        client,
        region,
        agg_geoid_type,
        wac_segments,
        dataset,
        fallback_policy,
        false,
    )
    .await
}

/// Query a region using the supplied client for LODES and TIGER, including
/// polygon resolution and optional TIGER DBF attribute retention.
pub async fn run_region_with_options(
    client: &RetryClient,
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
) -> Result<LodesTigerResponse, BamcensusError> {
    run_region_with_checksum_policy(
        client,
        region,
        agg_geoid_type,
        wac_segments,
        dataset,
        fallback_policy,
        keep_tiger_fields,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Query a region using the supplied client with explicit TIGER field retention and
/// LODES checksum verification policy.
#[allow(clippy::too_many_arguments)]
pub async fn run_region_with_checksum_policy(
    client: &RetryClient,
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    wac_segments: &[WacSegment],
    dataset: &LodesDataset,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesTigerResponse, BamcensusError> {
    let RegionFilter::Geometry {
        geometry,
        predicate,
    } = region
    else {
        let RegionFilter::GeoIdentifiers(identifiers) = region else {
            unreachable!()
        };
        let geoids = identifiers
            .iter()
            .map(|id| Geoid::try_from(id.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        return run_with_checksum_policy(
            client,
            &geoids,
            agg_geoid_type,
            wac_segments,
            dataset,
            fallback_policy,
            keep_tiger_fields,
            checksum_policy,
        )
        .await;
    };
    if checksum_policy.is_strict() && !dataset.edition().supports_checksums() {
        return Err(LehdError::UnsupportedChecksums {
            edition: dataset.edition(),
        }
        .into());
    }
    match dataset {
        LodesDataset::WAC { .. } => {}
        LodesDataset::RAC { edition, .. } => {
            if *edition != LodesEdition::Lodes8 {
                return Err(BamcensusError::UnsupportedQuery(format!(
                    "LODES RAC currently supports LODES8 only, got {edition}"
                )));
            }
        }
        LodesDataset::OD { .. } => {
            return Err(BamcensusError::UnsupportedQuery(
                "polygon LODES queries here support WAC and RAC datasets; use run_od_region_with_options for OD".to_string(),
            ));
        }
    }
    let target = agg_geoid_type.unwrap_or(GeoidType::Block);
    if matches!(target, GeoidType::Place | GeoidType::CountySubdivision) {
        return Err(BamcensusError::UnsupportedQuery(format!(
            "LODES cannot aggregate blocks to {target}"
        )));
    }
    let builder = TigerResourceBuilder::new(dataset.tiger_year())?;
    let mut resolved = spatial_resolver::resolve_polygon_with_options(
        client,
        &builder,
        geometry,
        target.into(),
        *predicate,
        None,
        keep_tiger_fields,
    )
    .await?;
    let matched_geoids: Vec<(Geoid, Geometry<f64>)> = resolved
        .matched_geometries
        .iter()
        .filter_map(|(id, geom)| id.as_geoid().map(|g| (g.clone(), geom.clone())))
        .collect();
    let (queries, tiger_errors) = spatial_lodes_queries(dataset, &matched_geoids);
    if queries.is_empty() {
        return finish_feature_response(Vec::new(), Vec::new(), tiger_errors, BTreeMap::new());
    }
    let agg = agg_geoid_type.map(|g| (g, bamcensus_core::ops::agg::NumericAggregation::Sum));
    let response = match dataset {
        LodesDataset::WAC { .. } => {
            lodes_api::run_wac_with_options(
                client,
                &queries,
                wac_segments,
                agg,
                fallback_policy,
                checksum_policy,
            )
            .await?
        }
        LodesDataset::RAC { .. } => {
            lodes_api::run_rac_with_options(
                client,
                &queries,
                wac_segments,
                agg,
                fallback_policy,
                checksum_policy,
            )
            .await?
        }
        LodesDataset::OD { .. } => unreachable!(),
    };
    let rows: Vec<(GeoIdentifier, Vec<_>)> =
        crate::ops::join::filter_to_geometries(response.rows, &matched_geoids)
            .into_iter()
            .map(|(g, v)| (GeoIdentifier::from(g), v))
            .collect();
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
    finish_feature_response(rows, vec![features], tiger_errors, response.selected_years)
}

/// Run a LODES OD query combined with TIGER geography data for explicit GEOIDs.
///
/// LODES OD files are downloaded only for the states present in `geoids` (or all states when
/// `geoids` is empty), then filtered by `od_join`. Because `OdPart::Aux` files are keyed by
/// workplace state (out-of-state home, in-state work), querying a single state with `Aux` and
/// `OdJoin::Origin` returns no rows, and `OdJoin::Both` returns only inbound flows into the
/// queried state(s).
pub async fn run_od(
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    let client = RetryClient::default();
    run_od_with_client(
        &client,
        geoids,
        agg_geoid_type,
        od_segments,
        dataset,
        od_join,
        fallback_policy,
    )
    .await
}

/// Run an OD GEOID query using the supplied client for all LODES and TIGER requests.
pub async fn run_od_with_client(
    client: &RetryClient,
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    run_od_with_options(
        client,
        geoids,
        agg_geoid_type,
        od_segments,
        dataset,
        od_join,
        fallback_policy,
        false,
    )
    .await
}

/// Run an OD GEOID query using the supplied client, optionally retaining TIGER/Line DBF attributes.
#[allow(clippy::too_many_arguments)]
pub async fn run_od_with_options(
    client: &RetryClient,
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    run_od_with_checksum_policy(
        client,
        geoids,
        agg_geoid_type,
        od_segments,
        dataset,
        od_join,
        fallback_policy,
        keep_tiger_fields,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Run an OD GEOID query using the supplied client with explicit TIGER field retention and
/// LODES checksum verification policy.
#[allow(clippy::too_many_arguments)]
pub async fn run_od_with_checksum_policy(
    client: &RetryClient,
    geoids: &[Geoid],
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    validate_od_dataset(dataset)?;
    if checksum_policy.is_strict() && !dataset.edition().supports_checksums() {
        return Err(LehdError::UnsupportedChecksums {
            edition: dataset.edition(),
        }
        .into());
    }

    let filter_geoids = match geoids.len() {
        0 => Geoid::all_states(),
        _ => geoids.to_vec(),
    };
    let state_geoids = filter_geoids
        .iter()
        .map(|g| g.to_state())
        .unique()
        .collect_vec();
    let lodes_queries = state_geoids
        .iter()
        .map(|geoid| dataset.create_query(geoid))
        .collect::<Result<Vec<_>, _>>()?;

    let agg_fn = bamcensus_core::ops::agg::NumericAggregation::Sum;
    let agg = agg_geoid_type.map(|g| (g, agg_fn));
    let lodes_response = lodes_api::run_od_with_options(
        client,
        &lodes_queries,
        od_segments,
        agg,
        fallback_policy,
        checksum_policy,
    )
    .await?;

    let od_filtered = filter_od_rows_by_geoids(lodes_response.rows, &filter_geoids, od_join);
    let join_geoids = collect_od_join_geoids(&od_filtered, od_join)
        .into_iter()
        .map(GeoIdentifier::from)
        .collect_vec();
    let join_geoid_refs = join_geoids.iter().collect_vec();

    let tiger_uri_builder = TigerResourceBuilder::new(dataset.tiger_year())?;
    let tiger_response = tiger_api::run_with_options(
        client,
        &tiger_uri_builder,
        &join_geoid_refs,
        keep_tiger_fields,
    )
    .await?;

    type NestedResult = (Vec<Vec<TigerFeature>>, Vec<TigerError>);
    let (tiger_features_nested, tiger_errors): NestedResult =
        tiger_response.into_iter().partition_result();

    let (join_dataset, join_errors) =
        crate::ops::join::od_dataset_with_features(od_filtered, tiger_features_nested, od_join)?;

    Ok(LodesOdTigerResponse {
        join_dataset,
        tiger_errors,
        join_errors,
        selected_years: lodes_response.selected_years,
    })
}

/// Run a LODES OD query for explicit GEOIDs or a polygonal region.
///
/// LODES OD files are downloaded only for the states overlapping `region` (or all states for an
/// empty `RegionFilter::Geoids`), then filtered by `od_join`. Because `OdPart::Aux` files are
/// keyed by workplace state (out-of-state home, in-state work), querying a single-state region
/// with `Aux` and `OdJoin::Origin` returns no rows, and `OdJoin::Both` returns only inbound
/// flows into the queried state(s).
pub async fn run_od_region(
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    let client = RetryClient::default();
    run_od_region_with_client(
        &client,
        region,
        agg_geoid_type,
        od_segments,
        dataset,
        od_join,
        fallback_policy,
    )
    .await
}

/// Query an OD region using the supplied client for LODES and TIGER, including polygon resolution.
pub async fn run_od_region_with_client(
    client: &RetryClient,
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    run_od_region_with_options(
        client,
        region,
        agg_geoid_type,
        od_segments,
        dataset,
        od_join,
        fallback_policy,
        false,
    )
    .await
}

/// Query an OD region using the supplied client, with optional TIGER DBF attribute retention.
#[allow(clippy::too_many_arguments)]
pub async fn run_od_region_with_options(
    client: &RetryClient,
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    run_od_region_with_checksum_policy(
        client,
        region,
        agg_geoid_type,
        od_segments,
        dataset,
        od_join,
        fallback_policy,
        keep_tiger_fields,
        ChecksumPolicy::BestEffort,
    )
    .await
}

/// Query an OD region using the supplied client with explicit TIGER field retention and
/// LODES checksum verification policy.
#[allow(clippy::too_many_arguments)]
pub async fn run_od_region_with_checksum_policy(
    client: &RetryClient,
    region: &RegionFilter,
    agg_geoid_type: &Option<GeoidType>,
    od_segments: &[OdJobSegment],
    dataset: &LodesDataset,
    od_join: OdJoin,
    fallback_policy: FallbackPolicy,
    keep_tiger_fields: bool,
    checksum_policy: ChecksumPolicy,
) -> Result<LodesOdTigerResponse, BamcensusError> {
    let RegionFilter::Geometry {
        geometry,
        predicate,
    } = region
    else {
        let RegionFilter::GeoIdentifiers(identifiers) = region else {
            unreachable!()
        };
        let geoids = identifiers
            .iter()
            .map(|id| Geoid::try_from(id.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        return run_od_with_checksum_policy(
            client,
            &geoids,
            agg_geoid_type,
            od_segments,
            dataset,
            od_join,
            fallback_policy,
            keep_tiger_fields,
            checksum_policy,
        )
        .await;
    };

    validate_od_dataset(dataset)?;
    if checksum_policy.is_strict() && !dataset.edition().supports_checksums() {
        return Err(LehdError::UnsupportedChecksums {
            edition: dataset.edition(),
        }
        .into());
    }
    let target = agg_geoid_type.unwrap_or(GeoidType::Block);
    if matches!(target, GeoidType::Place | GeoidType::CountySubdivision) {
        return Err(BamcensusError::UnsupportedQuery(format!(
            "LODES cannot aggregate blocks to {target}"
        )));
    }
    let builder = TigerResourceBuilder::new(dataset.tiger_year())?;
    let mut resolved = spatial_resolver::resolve_polygon_with_options(
        client,
        &builder,
        geometry,
        target.into(),
        *predicate,
        None,
        keep_tiger_fields,
    )
    .await?;
    let matched_geoids: Vec<(Geoid, Geometry<f64>)> = resolved
        .matched_geometries
        .iter()
        .filter_map(|(id, geom)| id.as_geoid().map(|g| (g.clone(), geom.clone())))
        .collect();
    let (queries, mut tiger_errors) = spatial_lodes_queries(dataset, &matched_geoids);
    if queries.is_empty() {
        return Ok(LodesOdTigerResponse {
            join_dataset: Vec::new(),
            tiger_errors,
            join_errors: Vec::new(),
            selected_years: BTreeMap::new(),
        });
    }
    let agg = agg_geoid_type.map(|g| (g, bamcensus_core::ops::agg::NumericAggregation::Sum));
    let response = lodes_api::run_od_with_options(
        client,
        &queries,
        od_segments,
        agg,
        fallback_policy,
        checksum_policy,
    )
    .await?;

    let matched_set: HashSet<Geoid> = matched_geoids
        .iter()
        .map(|(geoid, _)| geoid.clone())
        .collect();
    let od_filtered = filter_od_rows_by_geoid_set(response.rows, &matched_set, od_join);

    let mut features: Vec<TigerFeature> = resolved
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

    // For `OdJoin::Both`, an endpoint outside the polygon may still be needed.
    if od_join == OdJoin::Both {
        let missing_geoids: Vec<GeoIdentifier> = collect_od_join_geoids(&od_filtered, od_join)
            .into_iter()
            .filter(|g| !matched_set.contains(g))
            .map(GeoIdentifier::from)
            .collect();
        if !missing_geoids.is_empty() {
            let missing_refs = missing_geoids.iter().collect_vec();
            let extra_response =
                tiger_api::run_with_options(client, &builder, &missing_refs, keep_tiger_fields)
                    .await?;
            let (extra_nested, extra_errors): (Vec<Vec<TigerFeature>>, Vec<TigerError>) =
                extra_response.into_iter().partition_result();
            features.extend(extra_nested.into_iter().flatten());
            tiger_errors.extend(extra_errors);
        }
    }

    let (join_dataset, join_errors) =
        crate::ops::join::od_dataset_with_features(od_filtered, vec![features], od_join)?;

    Ok(LodesOdTigerResponse {
        join_dataset,
        tiger_errors,
        join_errors,
        selected_years: response.selected_years,
    })
}

fn validate_od_dataset(dataset: &LodesDataset) -> Result<(), BamcensusError> {
    match dataset {
        LodesDataset::OD { edition, .. } => {
            if *edition != LodesEdition::Lodes8 {
                return Err(BamcensusError::UnsupportedQuery(format!(
                    "LODES OD currently supports LODES8 only, got {edition}"
                )));
            }
            Ok(())
        }
        _ => Err(BamcensusError::UnsupportedQuery(
            "expected a LODES OD dataset".to_string(),
        )),
    }
}

fn geoid_matches_filter(geoid: &Geoid, filter_geoids: &[Geoid]) -> bool {
    filter_geoids
        .iter()
        .any(|p| p == geoid || p.is_parent_of(geoid) || geoid.is_parent_of(p))
}

fn filter_od_rows_by_geoids(
    rows: Vec<OdRecord>,
    filter_geoids: &[Geoid],
    od_join: OdJoin,
) -> Vec<OdRecord> {
    rows.into_iter()
        .filter(|row| match od_join {
            OdJoin::Origin => geoid_matches_filter(&row.origin, filter_geoids),
            OdJoin::Destination => geoid_matches_filter(&row.destination, filter_geoids),
            OdJoin::Both => {
                geoid_matches_filter(&row.origin, filter_geoids)
                    || geoid_matches_filter(&row.destination, filter_geoids)
            }
        })
        .collect()
}

fn filter_od_rows_by_geoid_set(
    rows: Vec<OdRecord>,
    matched_set: &HashSet<Geoid>,
    od_join: OdJoin,
) -> Vec<OdRecord> {
    rows.into_iter()
        .filter(|row| match od_join {
            OdJoin::Origin => matched_set.contains(&row.origin),
            OdJoin::Destination => matched_set.contains(&row.destination),
            OdJoin::Both => {
                matched_set.contains(&row.origin) || matched_set.contains(&row.destination)
            }
        })
        .collect()
}

fn collect_od_join_geoids(rows: &[OdRecord], od_join: OdJoin) -> Vec<Geoid> {
    let mut unique = HashSet::new();
    let mut out = Vec::new();
    for row in rows {
        match od_join {
            OdJoin::Origin => {
                if unique.insert(row.origin.clone()) {
                    out.push(row.origin.clone());
                }
            }
            OdJoin::Destination => {
                if unique.insert(row.destination.clone()) {
                    out.push(row.destination.clone());
                }
            }
            OdJoin::Both => {
                if unique.insert(row.origin.clone()) {
                    out.push(row.origin.clone());
                }
                if unique.insert(row.destination.clone()) {
                    out.push(row.destination.clone());
                }
            }
        }
    }
    out
}

fn spatial_lodes_queries(
    dataset: &LodesDataset,
    geometries: &[(Geoid, Geometry<f64>)],
) -> (Vec<LodesQuery>, Vec<TigerError>) {
    let mut queries = Vec::new();
    let mut errors = Vec::new();
    for state in geometries
        .iter()
        .map(|(geoid, _)| geoid.to_state())
        .unique()
    {
        match dataset.create_query(&state) {
            Ok(query) => queries.push(query),
            Err(LehdError::Geoid(geoid_err)) => errors.push(TigerError::Geoid(geoid_err)),
            Err(error) => errors.push(TigerError::ProgressBar(format!(
                "bamcensus cannot query LODES for {state}: {error}"
            ))),
        }
    }
    (queries, errors)
}

#[cfg(test)]
fn finish_response(
    lodes_filtered: Vec<(Geoid, Vec<WacValue>)>,
    tiger_rows_nested: Vec<Vec<(Geoid, Geometry<f64>)>>,
    tiger_errors: Vec<TigerError>,
    selected_years: BTreeMap<String, u64>,
) -> Result<LodesTigerResponse, BamcensusError> {
    let features = tiger_rows_nested
        .into_iter()
        .map(|group| {
            group
                .into_iter()
                .map(|(geoid, geometry)| TigerFeature {
                    geoid: GeoIdentifier::from(geoid),
                    geometry,
                    attributes: None,
                })
                .collect()
        })
        .collect();
    let lodes_ids = lodes_filtered
        .into_iter()
        .map(|(g, v)| (GeoIdentifier::from(g), v))
        .collect();
    finish_feature_response(lodes_ids, features, tiger_errors, selected_years)
}

fn finish_feature_response(
    lodes_filtered: Vec<(GeoIdentifier, Vec<WacValue>)>,
    tiger_features_nested: Vec<Vec<TigerFeature>>,
    tiger_errors: Vec<TigerError>,
    selected_years: BTreeMap<String, u64>,
) -> Result<LodesTigerResponse, BamcensusError> {
    let (join_dataset, join_errors) =
        crate::ops::join::dataset_with_features(lodes_filtered, tiger_features_nested)?;
    let output_dataset = join_dataset
        .into_iter()
        .flat_map(|(id, geometry, tiger_attributes, lodes_values)| {
            let geoid = id
                .into_geoid()
                .expect("LODES features must use hierarchical Geoid");
            lodes_values.into_iter().map(move |lodes_value| {
                LodesWacTigerRow::new(geoid.clone(), lodes_value, geometry.clone())
                    .with_tiger_attributes(tiger_attributes.clone())
            })
        })
        .collect_vec();

    let result = LodesTigerResponse {
        join_dataset: output_dataset,
        tiger_errors,
        join_errors,
        selected_years,
    };
    Ok(result)
}

fn filter_rows_by_geoids<T>(
    rows: Vec<(Geoid, Vec<T>)>,
    filter_geoids: &[Geoid],
) -> Vec<(Geoid, Vec<T>)> {
    rows.into_iter()
        .filter(|(c, _)| {
            filter_geoids
                .iter()
                .any(|p| p == c || p.is_parent_of(c) || c.is_parent_of(p))
        })
        .collect_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamcensus_core::model::identifier::{fips, HasGeoidString};
    use bamcensus_core::model::spatial::SpatialPredicate;
    use bamcensus_core::ops::agg::NumericAggregation;
    use bamcensus_lehd::model::WacValue;
    use geo::polygon;

    fn geometry() -> Geometry<f64> {
        Geometry::Polygon(
            polygon![(x: 0.0, y: 0.0), (x: 1.0, y: 0.0), (x: 0.0, y: 1.0), (x: 0.0, y: 0.0)],
        )
    }

    #[test]
    fn polygon_queries_deduplicate_states_and_report_unsupported_territories() {
        let geometries = vec![
            (Geoid::try_from("08031000100").unwrap(), geometry()),
            (Geoid::try_from("08059000100").unwrap(), geometry()),
            (Geoid::try_from("72001000100").unwrap(), geometry()),
        ];
        let (queries, errors) = spatial_lodes_queries(&LodesDataset::default(), &geometries);
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].state_code.to_fips_string(), "08");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("72"));
    }

    #[test]
    fn polygon_filter_selects_whole_aggregated_geographies() {
        let value = |n| vec![WacValue::new(WacSegment::C000, n)];
        let rows = vec![
            (Geoid::try_from("080310001001001").unwrap(), value(10.0)),
            (Geoid::try_from("080310001001002").unwrap(), value(20.0)),
            (Geoid::try_from("080310002001001").unwrap(), value(50.0)),
        ];
        let aggregated = bamcensus_lehd::ops::lodes_agg::aggregate_lodes_wac(
            &rows,
            GeoidType::CensusTract,
            NumericAggregation::Sum,
        )
        .unwrap();
        let geometries = vec![(Geoid::try_from("08031000100").unwrap(), geometry())];
        let selected = crate::ops::join::filter_to_geometries(aggregated, &geometries);
        let selected_years = BTreeMap::from([("08".to_string(), 2019)]);
        let result =
            finish_response(selected, vec![geometries], vec![], selected_years.clone()).unwrap();
        assert_eq!(result.join_dataset.len(), 1);
        assert_eq!(result.join_dataset[0].geoid.geoid_string(), "08031000100");
        assert_eq!(result.join_dataset[0].value.value, 30.0);
        assert!(result.join_errors.is_empty());
        assert_eq!(result.selected_years, selected_years);
    }

    #[tokio::test]
    async fn rejects_unsupported_polygon_lodes_queries_before_download() {
        let region = RegionFilter::new_geometry(geometry(), SpatialPredicate::Intersects).unwrap();
        for target in [GeoidType::Place, GeoidType::CountySubdivision] {
            let result = run_region(
                &region,
                &Some(target),
                &[WacSegment::C000],
                &LodesDataset::default(),
                FallbackPolicy::FailAlways,
            )
            .await;
            assert!(result
                .err()
                .unwrap()
                .to_string()
                .contains("cannot aggregate"));
        }
    }

    #[test]
    fn test_filter_rows_by_geoids_keeps_only_requested_county() {
        let rows = vec![
            (
                Geoid::CensusTract(fips::State(8), fips::County(31), fips::CensusTract(100)),
                vec![WacValue::new(WacSegment::C000, 10.0)],
            ),
            (
                Geoid::CensusTract(fips::State(8), fips::County(59), fips::CensusTract(200)),
                vec![WacValue::new(WacSegment::C000, 20.0)],
            ),
        ];
        let filter_geoids = vec![Geoid::County(fips::State(8), fips::County(31))];
        let filtered = filter_rows_by_geoids(rows, &filter_geoids);
        assert_eq!(filtered.len(), 1);
        assert_eq!(
            filtered[0].0,
            Geoid::CensusTract(fips::State(8), fips::County(31), fips::CensusTract(100))
        );
    }

    #[test]
    fn test_filter_rows_by_geoids_supports_same_level_state_aggregation() {
        let rows = vec![
            (
                Geoid::State(fips::State(8)),
                vec![WacValue::new(WacSegment::C000, 100.0)],
            ),
            (
                Geoid::State(fips::State(6)),
                vec![WacValue::new(WacSegment::C000, 200.0)],
            ),
        ];
        let filter_geoids = vec![Geoid::State(fips::State(8))];
        let filtered = filter_rows_by_geoids(rows, &filter_geoids);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0, Geoid::State(fips::State(8)));
    }

    #[test]
    fn od_join_modes_filter_collect_and_join_origin_destination_and_both() {
        use bamcensus_lehd::model::OdValue;
        use bamcensus_tiger::model::{TigerAttributes, TigerFieldValue};

        let denver = Geoid::try_from("08031").unwrap();
        let jeffco = Geoid::try_from("08059").unwrap();
        let adams = Geoid::try_from("08001").unwrap();
        let records = vec![
            OdRecord::new(
                jeffco.clone(),
                denver.clone(),
                vec![OdValue::new(OdJobSegment::S000, 15.0)],
            ),
            OdRecord::new(
                denver.clone(),
                adams.clone(),
                vec![OdValue::new(OdJobSegment::S000, 8.0)],
            ),
        ];
        let filter = vec![denver.clone()];

        let orig_filtered = filter_od_rows_by_geoids(records.clone(), &filter, OdJoin::Origin);
        assert_eq!(orig_filtered.len(), 1);
        assert_eq!(orig_filtered[0].origin, denver);
        assert_eq!(
            collect_od_join_geoids(&orig_filtered, OdJoin::Origin),
            vec![denver.clone()]
        );

        let dest_filtered = filter_od_rows_by_geoids(records.clone(), &filter, OdJoin::Destination);
        assert_eq!(dest_filtered.len(), 1);
        assert_eq!(dest_filtered[0].destination, denver);
        assert_eq!(
            collect_od_join_geoids(&dest_filtered, OdJoin::Destination),
            vec![denver.clone()]
        );

        let both_filtered = filter_od_rows_by_geoids(records, &filter, OdJoin::Both);
        assert_eq!(both_filtered.len(), 2);
        let both_geoids: HashSet<Geoid> = collect_od_join_geoids(&both_filtered, OdJoin::Both)
            .into_iter()
            .collect();
        assert_eq!(
            both_geoids,
            HashSet::from([jeffco.clone(), denver.clone(), adams.clone()])
        );

        let mut attrs = TigerAttributes::new();
        attrs.insert(
            "NAME".to_string(),
            TigerFieldValue::String("County".to_string()),
        );
        let features = vec![
            TigerFeature {
                geoid: GeoIdentifier::from(denver.clone()),
                geometry: geometry(),
                attributes: Some(attrs.clone()),
            },
            TigerFeature {
                geoid: GeoIdentifier::from(jeffco.clone()),
                geometry: geometry(),
                attributes: Some(attrs),
            },
        ];
        let (joined, join_errors) =
            crate::ops::join::od_dataset_with_features(both_filtered, vec![features], OdJoin::Both)
                .unwrap();
        assert_eq!(joined.len(), 1);
        assert!(joined[0].origin_geometry.is_some());
        assert!(joined[0].destination_geometry.is_some());
        assert!(joined[0].origin_tiger_attributes.is_some());
        assert!(joined[0].destination_tiger_attributes.is_some());
        assert_eq!(join_errors.len(), 1);
        assert!(matches!(
            &join_errors[0],
            JoinError::MissingGeometry { geoid, .. } if *geoid == GeoIdentifier::from(adams)
        ));
    }
}
