use crate::model::AcsType;
use bamcensus_core::{CoreError, GeoIdentifierError, GeoidError};
use thiserror::Error;

/// Errors arising from ACS API queries, response parsing, and aggregation.
#[derive(Debug, Error)]
pub enum AcsError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Geoid(#[from] GeoidError),

    #[error(transparent)]
    GeoIdentifier(#[from] GeoIdentifierError),

    #[error("unknown acs type {value}")]
    UnknownAcsType { value: u64 },

    #[error("ACS dataset {year} {acs_type} is not available at {url}")]
    DatasetUnavailable {
        year: u64,
        acs_type: AcsType,
        url: String,
    },

    #[error("invalid ACS variable(s) for {year} {acs_type}: {details}")]
    InvalidVariables {
        year: u64,
        acs_type: AcsType,
        details: String,
    },

    #[error("ACS variables metadata from {url} is missing top-level 'variables' object")]
    MissingVariablesObject { url: String },

    #[error("I/O error ({context}): {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to decode value as string: {value}")]
    ValueNotString { value: serde_json::Value },

    #[error("failed to decode value '{value}' as f64: {source}")]
    ValueNotF64 {
        value: String,
        #[source]
        source: std::num::ParseFloatError,
    },

    #[error("ACS value for {name} is not numeric (found {value}) but user requested aggregation")]
    NonNumericAggregationValue {
        name: String,
        value: serde_json::Value,
    },

    #[error("{0}")]
    InvalidQuery(String),

    #[error("failure calling {url}: {source}")]
    HttpMiddleware {
        url: String,
        #[source]
        source: reqwest_middleware::Error,
    },

    #[error("failure calling {url}: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("API request to {url} failed with HTTP status {status}")]
    HttpStatus { url: String, status: u16 },

    #[error("requested URL {url} has no content")]
    NoContent { url: String },

    #[error("failure parsing JSON for response from {url}: {source}")]
    JsonParse {
        url: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("JSON response root must be array")]
    ResponseNotArray,

    #[error("malformed ACS header")]
    MalformedHeader,

    #[error("contents of header not a string: {value}")]
    HeaderValueNotString { value: serde_json::Value },

    #[error("expected headers did not match found\nexpected: {expected}\nfound: {found}")]
    HeaderMismatch { expected: String, found: String },

    #[error("row should be an array, found: {row}")]
    RowNotArray { row: serde_json::Value },

    #[error("row should have length {expected}, found {found}")]
    RowTooShort { expected: usize, found: usize },

    #[error("raw geoid value should be string, found {value}")]
    RawGeoidNotString { value: serde_json::Value },

    #[error("errors during aggregation. first 5 unique errors:\n{summary}")]
    AggregationErrors { summary: String },

    #[error("progress bar error: {0}")]
    ProgressBar(String),
}
