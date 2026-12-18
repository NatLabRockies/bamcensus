use crate::error::{BamcensusError, JoinError};
use crate::model::lodes_od_tiger_row::LodesOdTigerRow;
use crate::model::od_join::OdJoin;
use bamcensus_core::model::identifier::Geoid;
use bamcensus_lehd::model::OdRecord;
use bamcensus_tiger::model::{TigerAttributes, TigerFeature};
use geo::Geometry;
use itertools::Itertools;
use kdam::BarExt;
use std::collections::{HashMap, HashSet};

type PartitionedJoinResult<T> = (Vec<(Geoid, Geometry, Vec<T>)>, Vec<JoinError>);
type PartitionedFeatureJoinResult<T> = (
    Vec<(Geoid, Geometry, Option<TigerAttributes>, Vec<T>)>,
    Vec<JoinError>,
);

pub(crate) fn filter_to_geometries<T>(
    rows: Vec<(Geoid, Vec<T>)>,
    geometries: &[(Geoid, Geometry<f64>)],
) -> Vec<(Geoid, Vec<T>)> {
    let matched: HashSet<_> = geometries.iter().map(|(geoid, _)| geoid).collect();
    rows.into_iter()
        .filter(|(geoid, _)| matched.contains(geoid))
        .collect()
}

/// joins a dataset with a geometry dataset. it is assumed that all Geoids in the data rows
/// are present in the tiger rows. this join builds an index over the geometries, steps through
/// the data row iterator, and looks up the geometry in the index. the geometry value is cloned
/// and added to a tuple with the original data.
pub fn dataset_with_geometries<T>(
    data_rows: Vec<(Geoid, Vec<T>)>,
    tiger_rows: Vec<Vec<(Geoid, Geometry<f64>)>>,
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
    data_rows: Vec<(Geoid, Vec<T>)>,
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
        .collect::<HashMap<Geoid, (Geometry, Option<TigerAttributes>)>>();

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
        .collect::<HashMap<Geoid, (Geometry, Option<TigerAttributes>)>>();

    let mut joined = Vec::new();
    let mut join_errors = Vec::new();

    for record in od_rows {
        let origin_feat = if matches!(od_join, OdJoin::Origin | OdJoin::Both) {
            match tiger_lookup.get(&record.origin) {
                Some(found) => Some(found),
                None => {
                    join_errors.push(JoinError::MissingGeometry {
                        geoid: record.origin.clone(),
                        value_count: record.values.len(),
                    });
                    let _ = pb.update(1);
                    continue;
                }
            }
        } else {
            None
        };

        let dest_feat = if matches!(od_join, OdJoin::Destination | OdJoin::Both) {
            match tiger_lookup.get(&record.destination) {
                Some(found) => Some(found),
                None => {
                    join_errors.push(JoinError::MissingGeometry {
                        geoid: record.destination.clone(),
                        value_count: record.values.len(),
                    });
                    let _ = pb.update(1);
                    continue;
                }
            }
        } else {
            None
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
