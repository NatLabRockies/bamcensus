use crate::error::{BamcensusError, JoinError};
use crate::model::lodes_od_tiger_row::LodesOdTigerRow;
use crate::model::od_join::OdJoin;
use bamcensus_core::model::identifier::{GeoIdentifier, Geoid};
use bamcensus_lehd::model::OdRecord;
use bamcensus_tiger::model::{TigerAttributes, TigerFeature};
use geo::Geometry;
use itertools::Itertools;
use kdam::BarExt;
use std::collections::{HashMap, HashSet};

type PartitionedJoinResult<T> = (Vec<(GeoIdentifier, Geometry, Vec<T>)>, Vec<JoinError>);
type PartitionedFeatureJoinResult<T> = (
    Vec<(GeoIdentifier, Geometry, Option<TigerAttributes>, Vec<T>)>,
    Vec<JoinError>,
);

pub(crate) fn filter_to_geometries<K: Eq + std::hash::Hash, T>(
    rows: Vec<(K, Vec<T>)>,
    geometries: &[(K, Geometry<f64>)],
) -> Vec<(K, Vec<T>)> {
    let matched: HashSet<_> = geometries.iter().map(|(geoid, _)| geoid).collect();
    rows.into_iter()
        .filter(|(geoid, _)| matched.contains(geoid))
        .collect()
}

/// joins a dataset with a geometry dataset. it is assumed that all identifiers in the data rows
/// are present in the tiger rows. this join builds an index over the geometries, steps through
/// the data row iterator, and looks up the geometry in the index. the geometry value is cloned
/// and added to a tuple with the original data.
pub fn dataset_with_geometries<T>(
    data_rows: Vec<(GeoIdentifier, Vec<T>)>,
    tiger_rows: Vec<Vec<(GeoIdentifier, Geometry<f64>)>>,
) -> Result<PartitionedJoinResult<T>, BamcensusError> {
    let features = tiger_rows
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
    let (joined, errors) = dataset_with_features(data_rows, features)?;
    let stripped = joined
        .into_iter()
        .map(|(geoid, geometry, _, values)| (geoid, geometry, values))
        .collect();
    Ok((stripped, errors))
}

/// Joins a dataset with TIGER features, preserving optional TIGER DBF attributes.
pub fn dataset_with_features<T>(
    data_rows: Vec<(GeoIdentifier, Vec<T>)>,
    tiger_features: Vec<Vec<TigerFeature>>,
) -> Result<PartitionedFeatureJoinResult<T>, BamcensusError> {
    let mut pb = kdam::Bar::builder()
        .total(data_rows.len())
        .desc("dataset join")
        .build()
        .map_err(BamcensusError::ProgressBar)?;

    let tiger_lookup = tiger_features
        .into_iter()
        .flatten()
        .map(|feature| {
            (
                feature.geoid.clone(),
                (feature.geometry, feature.attributes),
            )
        })
        .collect::<HashMap<GeoIdentifier, (Geometry, Option<TigerAttributes>)>>();

    let (join_dataset, join_errors) = data_rows
        .into_iter()
        .map(|(geoid, values)| {
            let row = match tiger_lookup.get(&geoid) {
                Some((geometry, attributes)) => {
                    Ok((geoid, geometry.clone(), attributes.clone(), values))
                }
                None => Err(JoinError::MissingGeometry {
                    geoid,
                    value_count: values.len(),
                }),
            };
            let _ = pb.update(1); // ignore progress failures
            row
        })
        .partition_result();

    eprintln!(); // finish progress bar
    Ok((join_dataset, join_errors))
}

type TigerLookupValue = (Geometry, Option<TigerAttributes>);

fn lookup_od_endpoint<'a>(
    tiger_lookup: &'a HashMap<GeoIdentifier, TigerLookupValue>,
    geoid: &Geoid,
    value_count: usize,
    enabled: bool,
) -> Result<Option<&'a TigerLookupValue>, JoinError> {
    if !enabled {
        return Ok(None);
    }
    let id = GeoIdentifier::from(geoid.clone());
    match tiger_lookup.get(&id) {
        Some(found) => Ok(Some(found)),
        None => Err(JoinError::MissingGeometry {
            geoid: id,
            value_count,
        }),
    }
}

/// Joins OD records with TIGER features according to [`OdJoin`] (`origin`, `destination`, or `both`).
pub fn od_dataset_with_features(
    od_rows: Vec<OdRecord>,
    tiger_features: Vec<Vec<TigerFeature>>,
    od_join: OdJoin,
) -> Result<(Vec<LodesOdTigerRow>, Vec<JoinError>), BamcensusError> {
    let mut pb = kdam::Bar::builder()
        .total(od_rows.len())
        .desc("OD dataset join")
        .build()
        .map_err(BamcensusError::ProgressBar)?;

    let tiger_lookup = tiger_features
        .into_iter()
        .flatten()
        .map(|feature| {
            (
                feature.geoid.clone(),
                (feature.geometry, feature.attributes),
            )
        })
        .collect::<HashMap<GeoIdentifier, (Geometry, Option<TigerAttributes>)>>();

    let mut joined = Vec::new();
    let mut join_errors = Vec::new();

    for record in od_rows {
        let origin_lookup_result = lookup_od_endpoint(
            &tiger_lookup,
            &record.origin,
            record.values.len(),
            matches!(od_join, OdJoin::Origin | OdJoin::Both),
        );
        let origin_feat = match origin_lookup_result {
            Ok(feat) => feat,
            Err(err) => {
                join_errors.push(err);
                let _ = pb.update(1);
                continue;
            }
        };

        let dest_lookup_result = lookup_od_endpoint(
            &tiger_lookup,
            &record.destination,
            record.values.len(),
            matches!(od_join, OdJoin::Destination | OdJoin::Both),
        );
        let dest_feat = match dest_lookup_result {
            Ok(feat) => feat,
            Err(err) => {
                join_errors.push(err);
                let _ = pb.update(1);
                continue;
            }
        };

        for value in record.values {
            let row =
                LodesOdTigerRow::new(record.origin.clone(), record.destination.clone(), value)
                    .with_origin_geometry(origin_feat.map(|(g, _)| g.clone()))
                    .with_destination_geometry(dest_feat.map(|(g, _)| g.clone()))
                    .with_origin_tiger_attributes(origin_feat.and_then(|(_, a)| a.clone()))
                    .with_destination_tiger_attributes(dest_feat.and_then(|(_, a)| a.clone()));
            joined.push(row);
        }
        let _ = pb.update(1);
    }

    eprintln!();
    Ok((joined, join_errors))
}
