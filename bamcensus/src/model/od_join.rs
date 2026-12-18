use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt::Display;

/// Selects which endpoint(s) of a LODES Origin-Destination (OD) record are joined to TIGER geometries.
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
