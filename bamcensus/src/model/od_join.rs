use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt::Display;

/// Selects which endpoint(s) of a LODES Origin-Destination (OD) record are filtered by the
/// queried region and joined to TIGER geometries.
///
/// # Region & File Scoping
///
/// LODES OD queries download state files only for the states overlapping the input region (or all
/// states when no GEOID filter is provided). Because LODES [`OdPart::Aux`](bamcensus_lehd::model::OdPart::Aux)
/// files are keyed by **workplace** state and contain only out-of-state home to in-state work
/// flows:
/// - `Origin` with `Aux` on a single-state region returns 0 rows (all origins in that state's
///   `aux` file are out-of-state); multi-state regions only capture flows between the queried states.
/// - `Both` with `Aux` returns inbound cross-state flows into the queried state(s) and omits
///   outbound flows to unqueried states.
#[derive(Default, ValueEnum, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OdJoin {
    /// Join TIGER geometries to the origin (`h_geocode`, residence) GEOID.
    Origin,
    /// Join TIGER geometries to the destination (`w_geocode`, workplace) GEOID.
    #[default]
    Destination,
    /// Join TIGER geometries to both origin and destination GEOIDs.
    Both,
}

impl Display for OdJoin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Origin => write!(f, "origin"),
            Self::Destination => write!(f, "destination"),
            Self::Both => write!(f, "both"),
        }
    }
}
