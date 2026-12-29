use crate::model::identifier::{GeoIdentifierType, GeoidType};
use thiserror::Error;

/// Errors arising from GEOID, FIPS, and state code parsing or conversion.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GeoidError {
    #[error("GEOID must contain only ASCII characters, found: {value}")]
    NonAscii { value: String },

    #[error("unsupported GEOID type with length {len}: {value}")]
    UnsupportedLength { len: usize, value: String },

    #[error("for {geoid_type} geoid, expected {expected}-digit value, found: {found}")]
    ExpectedLength {
        geoid_type: GeoidType,
        expected: &'static str,
        found: String,
    },

    #[error("for {geoid_type}-level query, expected {expected} geoid column(s), found {found}: {values}")]
    ColumnCountMismatch {
        geoid_type: GeoidType,
        expected: usize,
        found: usize,
        values: String,
    },

    #[error("raw geoid value should be a string wrapping an integer, found '{value}': {source}")]
    InvalidNumericComponent {
        value: String,
        #[source]
        source: std::num::ParseIntError,
    },

    #[error("cannot read first digit of block as integer: {source}")]
    InvalidBlockGroupDigit {
        #[source]
        source: std::num::ParseIntError,
    },

    #[error("{target_type} not a parent type of {source_type}, cannot truncate geoid")]
    InvalidTruncation {
        source_type: GeoidType,
        target_type: GeoidType,
    },

    #[error("unknown FIPS state code {code}")]
    UnknownStateFips { code: String },

    #[error("{source_type} geoid does not contain a county geoid")]
    MissingCounty { source_type: GeoidType },

    #[error("{source_type} geoid does not contain a census tract geoid")]
    MissingCensusTract { source_type: GeoidType },
}

/// Errors arising from spatial predicates and region filter validation.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum SpatialError {
    #[error("area overlap fraction must be finite and in (0, 1], got {value}")]
    InvalidAreaOverlapFraction { value: f64 },

    #[error("unknown spatial predicate: {value}")]
    UnknownPredicate { value: String },

    #[error("invalid area overlap fraction '{value}': {source}")]
    InvalidAreaOverlapParse {
        value: String,
        #[source]
        source: std::num::ParseFloatError,
    },

    #[error("query bounding box must have finite min < max coordinates")]
    InvalidBoundingBox,

    #[error("query geometry must not be empty")]
    EmptyGeometry,

    #[error("query polygon must not be empty")]
    EmptyPolygon,

    #[error("query geometry must be a polygon or multipolygon")]
    NonPolygonalGeometry,

    #[error("query geometry must contain only polygons or multipolygons")]
    NonPolygonalCollection,

    #[error(
        "query geometry must use finite longitude/latitude coordinates in EPSG:4269 or EPSG:4326"
    )]
    InvalidCoordinates,
}

/// Errors arising from [`crate::model::identifier::GeoIdentifier`] parsing or conversion.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GeoIdentifierError {
    #[error(transparent)]
    Geoid(#[from] GeoidError),

    #[error("GeoIdentifier must contain only ASCII characters, found: {value}")]
    NonAscii { value: String },

    #[error("for {identifier_type} identifier, expected {expected}-digit value, found: {found}")]
    ExpectedLength {
        identifier_type: GeoIdentifierType,
        expected: &'static str,
        found: String,
    },

    #[error(
        "for {identifier_type}-level query, expected {expected} identifier column(s), found {found}: {values}"
    )]
    ColumnCountMismatch {
        identifier_type: GeoIdentifierType,
        expected: usize,
        found: usize,
        values: String,
    },

    #[error(
        "raw identifier value should be a string wrapping an integer, found '{value}': {source}"
    )]
    InvalidNumericComponent {
        value: String,
        #[source]
        source: std::num::ParseIntError,
    },

    #[error("unknown identifier type '{value}'")]
    UnknownIdentifierType { value: String },

    #[error("{identifier_type} is not a hierarchical Geoid type")]
    NotAGeoid { identifier_type: GeoIdentifierType },
}

/// Unified error type for `bamcensus-core`.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum CoreError {
    #[error(transparent)]
    Geoid(#[from] GeoidError),

    #[error(transparent)]
    GeoIdentifier(#[from] GeoIdentifierError),

    #[error(transparent)]
    Spatial(#[from] SpatialError),
}
