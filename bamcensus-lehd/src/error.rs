use super::model::LodesEdition;
use bamcensus_core::{CoreError, GeoidError};
use thiserror::Error;

/// Errors arising from LEHD/LODES dataset queries, downloads, parsing, and aggregation.
#[derive(Debug, Error)]
pub enum LehdError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Geoid(#[from] GeoidError),

    #[error("unknown WAC Segment {value}")]
    UnknownWacSegment { value: String },

    #[error("unknown OD Segment {value}")]
    UnknownOdSegment { value: String },

    #[error("{dataset} currently supports LODES8 only, got {edition}")]
    UnsupportedEdition {
        dataset: String,
        edition: LodesEdition,
    },

    #[error("{edition} does not support checksums for verification (required by --strict flag)")]
    UnsupportedChecksums { edition: LodesEdition },

    #[error("LODES checksum file not found (required by --strict flag): {url}")]
    ChecksumMissing { url: String },

    #[error("invalid LODES checksum file at {url}: {reason}")]
    InvalidChecksum { url: String, reason: String },

    #[error("LODES checksum mismatch for {url}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        url: String,
        expected: String,
        actual: String,
    },

    #[error("failure reading LODES stream from {url}: {source}")]
    Io {
        url: String,
        #[source]
        source: std::io::Error,
    },

    #[error("{0}")]
    InvalidFallbackPolicy(String),

    #[error("LODES data is not available in {year} for {state_name} (code {state_fips})")]
    UnavailableStateYear {
        year: u64,
        state_name: String,
        state_fips: String,
    },

    #[error("failure sending LODES HTTP request to {url}: {source}")]
    HttpMiddleware {
        url: String,
        #[source]
        source: reqwest_middleware::Error,
    },

    #[error("failure reading LODES response from {url}: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("LODES HTTP error {status}: {url}")]
    HttpStatus { url: String, status: u16 },

    #[error("failure reading LODES response row: {source}")]
    Csv {
        #[from]
        source: csv::Error,
    },

    #[error("LODES data not available for {query}")]
    DataUnavailable { query: String },

    #[error("multiple LODES source years selected for state {state}: {previous} and {current}")]
    ConflictingSourceYears {
        state: String,
        previous: u64,
        current: u64,
    },

    #[error("errors during aggregation. first 5 unique errors:\n{summary}")]
    AggregationErrors { summary: String },

    #[error("progress bar error: {0}")]
    ProgressBar(String),
}
