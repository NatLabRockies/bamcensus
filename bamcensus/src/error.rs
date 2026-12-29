use bamcensus_acs::AcsError;
use bamcensus_core::model::identifier::GeoIdentifier;
use bamcensus_core::{CoreError, GeoIdentifierError, GeoidError, SpatialError};
use bamcensus_lehd::LehdError;
use bamcensus_tiger::TigerError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors arising when joining dataset records with TIGER geometries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
pub enum JoinError {
    #[error("geometry not found for geoid {geoid}, has {value_count} values from API response")]
    MissingGeometry {
        geoid: GeoIdentifier,
        value_count: usize,
    },
}

/// Top-level error type for the `bamcensus` crate and CLI applications.
#[derive(Debug, Error)]
pub enum BamcensusError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Geoid(#[from] GeoidError),

    #[error(transparent)]
    GeoIdentifier(#[from] GeoIdentifierError),

    #[error(transparent)]
    Spatial(#[from] SpatialError),

    #[error(transparent)]
    Tiger(Box<TigerError>),

    #[error(transparent)]
    Acs(Box<AcsError>),

    #[error(transparent)]
    Lehd(Box<LehdError>),

    #[error(transparent)]
    Join(#[from] JoinError),

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("{context}: {source}")]
    Csv {
        context: String,
        #[source]
        source: csv::Error,
    },

    #[error("{context}: {source}")]
    Json {
        context: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("progress bar error: {0}")]
    ProgressBar(String),

    #[error("geozero error: {0}")]
    Geozero(#[from] geozero::error::GeozeroError),

    #[error("{context}: {source}")]
    Shapefile {
        context: String,
        #[source]
        source: shapefile::Error,
    },

    #[error("{0}")]
    InvalidCliArgs(String),

    #[error("{0}")]
    UnsupportedQuery(String),
}

impl From<TigerError> for BamcensusError {
    fn from(err: TigerError) -> Self {
        Self::Tiger(Box::new(err))
    }
}

impl From<AcsError> for BamcensusError {
    fn from(err: AcsError) -> Self {
        Self::Acs(Box::new(err))
    }
}

impl From<LehdError> for BamcensusError {
    fn from(err: LehdError) -> Self {
        Self::Lehd(Box::new(err))
    }
}
