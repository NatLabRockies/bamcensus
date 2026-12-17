use crate::error::{BamcensusError, JoinError};
use bamcensus_core::model::identifier::Geoid;
use geo::Geometry;
use itertools::Itertools;
use kdam::BarExt;
use std::collections::{HashMap, HashSet};

type PartitionedJoinResult<T> = (Vec<(Geoid, Geometry, Vec<T>)>, Vec<JoinError>);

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
    let mut pb = kdam::Bar::builder()
        .total(data_rows.len())
        .desc("dataset join")
        .build()
        .map_err(BamcensusError::ProgressBar)?;

    let tiger_lookup = tiger_rows
        .into_iter()
        .flatten()
        .collect::<HashMap<Geoid, Geometry>>();

    let (join_dataset, join_errors) = data_rows
        .into_iter()
        .map(|(geoid, values)| {
            let row = match tiger_lookup.get(&geoid) {
                Some(geometry) => Ok((geoid, geometry.clone(), values)),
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
