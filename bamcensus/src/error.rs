use bamcensus_acs::AcsError;
use bamcensus_core::model::identifier::Geoid;
use bamcensus_core::{CoreError, GeoidError, SpatialError};
use bamcensus_lehd::LehdError;
use bamcensus_tiger::TigerError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors arising when joining dataset records with TIGER geometries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
pub enum JoinError {
    #[error("geometry not found for geoid {geoid}, has {value_count} values from API response")]
    MissingGeometry { geoid: Geoid, value_count: usize },
}

/// Top-level error type for the `bamcensus` crate and CLI applications.
#[derive(Debug, Error)]
pub enum BamcensusError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Geoid(#[from] GeoidError),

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

/// Prints an error and its `source()` chain to `stderr`, returning an appropriate [`std::process::ExitCode`].
pub fn report_cli_result(result: Result<(), BamcensusError>) -> std::process::ExitCode {
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            let mut source = std::error::Error::source(&err);
            while let Some(cause) = source {
                eprintln!("  caused by: {cause}");
                source = cause.source();
            }
            std::process::ExitCode::FAILURE
        }
    }
}
