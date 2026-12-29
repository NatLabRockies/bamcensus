use crate::error::TigerError;
use crate::model::{TigerAttributes, TigerResource, TigerResourceBuilder};
use crate::ops::tiger_api::read_resource;
use bamcensus_core::error::SpatialError;
use bamcensus_core::model::identifier::{
    fips, GeoIdentifier, GeoIdentifierType, Geoid, GeoidType, HasGeoIdentifierString,
};
use bamcensus_core::model::spatial::{RegionFilter, SpatialPredicate};
use bamcensus_core::ops::http::RetryClient;
use futures::{stream, StreamExt, TryStreamExt};
use geo::{Area, BooleanOps, BoundingRect, Centroid, Contains, Intersects, Relate};
use geo_types::{Geometry, MultiPolygon, Rect};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;

/// Default maximum number of concurrent TIGER/Line archive downloads.
pub const DEFAULT_MAX_CONCURRENCY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(7);

/// Geometries selected at the requested level and conservative parent identifiers
/// suitable for broader data queries.
pub struct ResolvedRegion {
    pub matched_geometries: Vec<(GeoIdentifier, Geometry<f64>)>,
    pub parent_geoids: Vec<GeoIdentifier>,
    /// Optional TIGER/Line DBF attributes keyed by identifier when `keep_tiger_fields` is enabled.
    pub matched_attributes: HashMap<GeoIdentifier, TigerAttributes>,
}

/// Resolve a polygon to TIGER geometries and identifiers for the builder's vintage.
///
/// The calculation is planar in longitude/latitude coordinates, including
/// area fractions; it is not an equal-area or geodesic calculation. Inputs
/// must be topologically valid, and polygons crossing the antimeridian must
/// first be split there. Errors in any archive fail the whole resolution.
///
/// Coarse parent selection uses bounding boxes, not the requested predicate.
/// This is conservative even when a geometry's centroid lies outside it.
pub async fn resolve_polygon(
    client: &RetryClient,
    builder: &TigerResourceBuilder,
    query_geom: &Geometry<f64>,
    target_type: GeoIdentifierType,
    predicate: SpatialPredicate,
    max_concurrency: Option<NonZeroUsize>,
) -> Result<ResolvedRegion, TigerError> {
    resolve_polygon_with_options(
        client,
        builder,
        query_geom,
        target_type,
        predicate,
        max_concurrency,
        false,
    )
    .await
}

/// Resolve a polygon to TIGER geometries and identifiers for the builder's vintage,
/// optionally retaining all DBF attributes on matched target geometries.
pub async fn resolve_polygon_with_options(
    client: &RetryClient,
    builder: &TigerResourceBuilder,
    query_geom: &Geometry<f64>,
    target_type: GeoIdentifierType,
    predicate: SpatialPredicate,
    max_concurrency: Option<NonZeroUsize>,
    keep_tiger_fields: bool,
) -> Result<ResolvedRegion, TigerError> {
    let max_concurrency = max_concurrency.unwrap_or(DEFAULT_MAX_CONCURRENCY);
    predicate.validate()?;
    let polygons = RegionFilter::normalize_polygonal_geometry(query_geom.clone())?.0;
    for polygon in &polygons {
        if polygon.unsigned_area() <= 0.0 {
            return Err(TigerError::NonPositivePolygonArea);
        }
        for ring in std::iter::once(polygon.exterior()).chain(polygon.interiors()) {
            if ring.0.windows(2).any(|p| (p[0].x - p[1].x).abs() > 180.0) {
                return Err(TigerError::AntimeridianCrossing);
            }
        }
    }
    // Union the components so overlapping input features represent a single region.
    let mut parts = polygons.into_iter();
    let mut query = MultiPolygon(vec![parts.next().ok_or(SpatialError::EmptyGeometry)?]);
    for polygon in parts {
        query = query.union(&MultiPolygon(vec![polygon]));
    }
    let bounds = query.bounding_rect().ok_or(SpatialError::EmptyGeometry)?;

    if let Some(national_dummy) = national_dummy_identifier(target_type) {
        let resource = builder.create_resource(&national_dummy)?;
        let rows = load_resources(
            client,
            vec![resource],
            &query,
            bounds,
            Some(predicate),
            max_concurrency,
            keep_tiger_fields,
        )
        .await?;
        return Ok(result_from_matches(rows));
    }

    let target_geoid_type = GeoidType::try_from(target_type)?;

    let states = if matches!(builder, TigerResourceBuilder::Tiger2010)
        || target_geoid_type == GeoidType::Place
        || target_geoid_type == GeoidType::State
    {
        let all_states = if matches!(builder, TigerResourceBuilder::Tiger2010) {
            let mut states = Geoid::all_states();
            states.extend([60, 66, 69, 72, 78].map(|s| Geoid::State(fips::State(s))));
            states
        } else {
            vec![Geoid::State(fips::State(1))]
        };
        let resources = resources_for(builder, GeoidType::State, &all_states)?;
        let mode = if target_geoid_type == GeoidType::State {
            Some(predicate)
        } else {
            None
        };
        let rows = load_resources(
            client,
            resources,
            &query,
            bounds,
            mode,
            max_concurrency,
            mode.is_some() && keep_tiger_fields,
        )
        .await?;
        if target_geoid_type == GeoidType::State {
            return Ok(result_from_matches(rows));
        }
        rows.into_iter()
            .filter_map(|(id, _, _)| id.into_geoid())
            .collect()
    } else {
        Vec::new()
    };

    if target_geoid_type == GeoidType::Place {
        let resources = resources_for(builder, target_geoid_type, &states)?;
        let rows = load_resources(
            client,
            resources,
            &query,
            bounds,
            Some(predicate),
            max_concurrency,
            keep_tiger_fields,
        )
        .await?;
        let parents = states.into_iter().map(GeoIdentifier::from).collect();
        return Ok(result_with_parents(rows, parents));
    }

    let county_scopes = if matches!(builder, TigerResourceBuilder::Tiger2010) {
        states
    } else {
        vec![Geoid::State(fips::State(1))]
    };
    let resources = resources_for(builder, GeoidType::County, &county_scopes)?;
    let mode = if target_geoid_type == GeoidType::County {
        Some(predicate)
    } else {
        None
    };
    let counties = load_resources(
        client,
        resources,
        &query,
        bounds,
        mode,
        max_concurrency,
        mode.is_some() && keep_tiger_fields,
    )
    .await?;
    if target_geoid_type == GeoidType::County {
        return Ok(result_from_matches(counties));
    }
    let parent_geoids: Vec<_> = counties
        .into_iter()
        .filter_map(|(id, _, _)| id.into_geoid())
        .collect();

    let resources = resources_for(builder, target_geoid_type, &parent_geoids)?;
    let rows = load_resources(
        client,
        resources,
        &query,
        bounds,
        Some(predicate),
        max_concurrency,
        keep_tiger_fields,
    )
    .await?;
    let parents = parent_geoids.into_iter().map(GeoIdentifier::from).collect();
    Ok(result_with_parents(rows, parents))
}

fn national_dummy_identifier(target_type: GeoIdentifierType) -> Option<GeoIdentifier> {
    match target_type {
        GeoIdentifierType::UrbanArea => Some(GeoIdentifier::UrbanArea(fips::UrbanArea(0))),
        GeoIdentifierType::Cbsa => Some(GeoIdentifier::Cbsa(fips::Cbsa(0))),
        GeoIdentifierType::Csa => Some(GeoIdentifier::Csa(fips::Csa(0))),
        GeoIdentifierType::Zcta => Some(GeoIdentifier::Zcta(fips::ZipCodeTabulationArea(0))),
        _ => None,
    }
}

/// Resolve a polygon to geographic identifiers without returning their geometries.
pub async fn resolve_geoids(
    client: &RetryClient,
    builder: &TigerResourceBuilder,
    query_geom: &Geometry<f64>,
    target_type: GeoIdentifierType,
    predicate: SpatialPredicate,
    max_concurrency: Option<NonZeroUsize>,
) -> Result<Vec<GeoIdentifier>, TigerError> {
    Ok(resolve_polygon(
        client,
        builder,
        query_geom,
        target_type,
        predicate,
        max_concurrency,
    )
    .await?
    .matched_geometries
    .into_iter()
    .map(|(geoid, _)| geoid)
    .collect())
}

type LoadedResourceRow = (GeoIdentifier, Geometry<f64>, Option<TigerAttributes>);

fn result_from_matches(rows: Vec<LoadedResourceRow>) -> ResolvedRegion {
    let parent_geoids = rows.iter().map(|(geoid, _, _)| geoid.clone()).collect();
    result_with_parents(rows, parent_geoids)
}

fn result_with_parents(
    rows: Vec<LoadedResourceRow>,
    parent_geoids: Vec<GeoIdentifier>,
) -> ResolvedRegion {
    let mut matched_geometries = Vec::with_capacity(rows.len());
    let mut matched_attributes = HashMap::new();
    for (geoid, geometry, attrs) in rows {
        if let Some(attrs) = attrs {
            matched_attributes.insert(geoid.clone(), attrs);
        }
        matched_geometries.push((geoid, geometry));
    }
    ResolvedRegion {
        matched_geometries,
        parent_geoids,
        matched_attributes,
    }
}

fn resources_for(
    builder: &TigerResourceBuilder,
    target: GeoidType,
    parents: &[Geoid],
) -> Result<Vec<TigerResource>, TigerError> {
    let mut resources = HashSet::new();
    for parent in parents {
        let state = parent.state_fips();
        let county = match parent {
            Geoid::County(_, county) => *county,
            _ => fips::County(0),
        };
        let child = match target {
            GeoidType::State => Geoid::State(state),
            GeoidType::County => Geoid::County(state, county),
            GeoidType::CountySubdivision => {
                Geoid::CountySubdivision(state, county, fips::CountySubdivision(0))
            }
            GeoidType::Place => Geoid::Place(state, fips::Place(0)),
            GeoidType::CensusTract => Geoid::CensusTract(state, county, fips::CensusTract(0)),
            GeoidType::BlockGroup => {
                Geoid::BlockGroup(state, county, fips::CensusTract(0), fips::BlockGroup(0))
            }
            GeoidType::Block => Geoid::Block(
                state,
                county,
                fips::CensusTract(0),
                fips::Block("0000".to_string()),
            ),
        };
        resources.insert(builder.create_resource(&GeoIdentifier::from(child))?);
    }
    let mut resources: Vec<_> = resources.into_iter().collect();
    resources.sort_by(|a, b| a.uri.cmp(&b.uri));
    Ok(resources)
}

async fn load_resources(
    client: &RetryClient,
    resources: Vec<TigerResource>,
    query: &MultiPolygon<f64>,
    bounds: Rect<f64>,
    predicate: Option<SpatialPredicate>,
    max_concurrency: NonZeroUsize,
    keep_tiger_fields: bool,
) -> Result<Vec<LoadedResourceRow>, TigerError> {
    let rows = stream::iter(resources.into_iter().map(|resource| async move {
        read_resource(
            client,
            &resource,
            keep_tiger_fields,
            |geoid, geometry, attributes| {
                if !matches!(geometry, Geometry::Polygon(_) | Geometry::MultiPolygon(_)) {
                    return Err(TigerError::NonPolygonalRecord);
                }
                let Some(shape_bounds) = geometry.bounding_rect() else {
                    return Err(TigerError::NonPolygonalRecord);
                };
                if !shape_bounds.intersects(&bounds) {
                    return Ok(None);
                }
                if let Some(predicate) = predicate {
                    if !matches_predicate(query, &geometry, predicate)? {
                        return Ok(None);
                    }
                }
                Ok(Some((geoid, geometry, attributes)))
            },
        )
        .await
        .map_err(|source| TigerError::Resource {
            uri: resource.uri,
            source: Box::new(source),
        })
    }))
    .buffer_unordered(max_concurrency.get())
    .try_collect::<Vec<_>>()
    .await?;
    let mut rows: Vec<_> = rows.into_iter().flatten().collect();
    rows.sort_by_key(|(geoid, _, _)| geoid.geo_identifier_string());
    Ok(rows)
}

fn matches_predicate(
    query: &MultiPolygon<f64>,
    geometry: &Geometry<f64>,
    predicate: SpatialPredicate,
) -> Result<bool, TigerError> {
    let candidate = match geometry {
        Geometry::Polygon(p) => Cow::Owned(MultiPolygon(vec![p.clone()])),
        Geometry::MultiPolygon(p) => Cow::Borrowed(p),
        _ => return Err(TigerError::NonPolygonalGeometry),
    };
    Ok(match predicate {
        SpatialPredicate::Intersects => query.intersects(candidate.as_ref()),
        SpatialPredicate::CentroidWithin => {
            let centroid = candidate.centroid().ok_or(TigerError::MissingCentroid)?;
            query.contains(&centroid)
        }
        SpatialPredicate::Within => candidate.relate(query).is_coveredby(),
        SpatialPredicate::AreaOverlap { min_fraction } => {
            let area = candidate.unsigned_area();
            if area <= 0.0 || !area.is_finite() {
                return Err(TigerError::InvalidGeometryArea);
            }
            candidate.intersection(query).unsigned_area() / area >= min_fraction
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{polygon, Polygon};

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon<f64> {
        polygon![(x: x0, y: y0), (x: x1, y: y0), (x: x1, y: y1), (x: x0, y: y1), (x: x0, y: y0)]
    }

    #[test]
    fn predicates_handle_touching_containment_and_overlap_thresholds() {
        let query = MultiPolygon(vec![square(0.0, 0.0, 2.0, 2.0)]);
        let inside = Geometry::Polygon(square(0.0, 0.0, 1.0, 1.0));
        let half = Geometry::Polygon(square(1.0, 0.0, 3.0, 2.0));
        let touching = Geometry::Polygon(square(2.0, 0.0, 3.0, 1.0));
        assert!(matches_predicate(&query, &inside, SpatialPredicate::Within).unwrap());
        assert!(!matches_predicate(&query, &half, SpatialPredicate::Within).unwrap());
        assert!(matches_predicate(&query, &touching, SpatialPredicate::Intersects).unwrap());
        assert!(!matches_predicate(&query, &touching, SpatialPredicate::CentroidWithin).unwrap());
        assert!(matches_predicate(
            &query,
            &half,
            SpatialPredicate::AreaOverlap { min_fraction: 0.5 }
        )
        .unwrap());
        assert!(!matches_predicate(
            &query,
            &half,
            SpatialPredicate::AreaOverlap {
                min_fraction: 0.5001
            }
        )
        .unwrap());
        assert!(!matches_predicate(
            &query,
            &touching,
            SpatialPredicate::AreaOverlap { min_fraction: 0.01 }
        )
        .unwrap());
        // The centroid is on the query boundary, not in its interior.
        assert!(!matches_predicate(&query, &half, SpatialPredicate::CentroidWithin).unwrap());
    }

    #[test]
    fn resource_scopes_follow_vintage_and_deduplicate() {
        let counties = vec![
            Geoid::try_from("08031").unwrap(),
            Geoid::try_from("08059").unwrap(),
        ];
        let old = TigerResourceBuilder::new(2010).unwrap();
        let new = TigerResourceBuilder::new(2020).unwrap();
        let old_subdivisions =
            resources_for(&old, GeoidType::CountySubdivision, &counties).unwrap();
        assert_eq!(old_subdivisions.len(), 2);
        assert!(old_subdivisions
            .iter()
            .all(|r| r.file_scope == Some(GeoidType::County)));
        assert_eq!(
            resources_for(&new, GeoidType::CensusTract, &counties)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            resources_for(&old, GeoidType::CensusTract, &counties)
                .unwrap()
                .len(),
            2
        );
        assert!(resources_for(&new, GeoidType::Block, &[])
            .unwrap()
            .is_empty());
    }
}
