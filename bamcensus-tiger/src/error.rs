use bamcensus_core::model::identifier::GeoIdentifierType;
use bamcensus_core::{CoreError, GeoIdentifierError, GeoidError, SpatialError};
use thiserror::Error;

/// Errors arising from TIGER/Line downloads, shapefile/archive parsing, and spatial resolution.
#[derive(Debug, Error)]
pub enum TigerError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Geoid(#[from] GeoidError),

    #[error(transparent)]
    GeoIdentifier(#[from] GeoIdentifierError),

    #[error(transparent)]
    Spatial(#[from] SpatialError),

    #[error("unsupported TIGER year {year}")]
    UnsupportedYear { year: u64 },

    #[error("unsupported TIGER geography '{identifier_type}' for year {year}")]
    UnsupportedGeography {
        year: u64,
        identifier_type: GeoIdentifierType,
    },

    #[error("HTTP error retrieving TIGER archive {uri}: {source}")]
    HttpMiddleware {
        uri: String,
        #[source]
        source: reqwest_middleware::Error,
    },

    #[error("HTTP error retrieving TIGER archive {uri}: {source}")]
    Http {
        uri: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("HTTP {status} retrieving TIGER archive {uri}")]
    HttpStatus { uri: String, status: u16 },

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("{context}: {source}")]
    Zip {
        context: String,
        #[source]
        source: zip::result::ZipError,
    },

    #[error("no files in archive have '{suffix}' suffix")]
    MissingZipEntry { suffix: String },

    #[error("{context}: {source}")]
    Shapefile {
        context: String,
        #[source]
        source: geozero::shp::Error,
    },

    #[error("{context}: {source}")]
    Geozero {
        context: String,
        #[source]
        source: geozero::error::GeozeroError,
    },

    #[error("could not find any of {candidates} in shapefile")]
    MissingGeoidColumn { candidates: String },

    #[error("value at Geoid field '{field}' is empty, should be a GEOID string")]
    EmptyGeoidField { field: String },

    #[error("value at column '{field}' is not valid GEOID, found '{value}'")]
    InvalidGeoidFieldType { field: String, value: String },

    #[error("invalid TIGER cache path {path}")]
    InvalidCachePath { path: String },

    #[error("{context}: {source}")]
    WktParse {
        context: String,
        #[source]
        source: geozero::error::GeozeroError,
    },

    #[error("{context}: {source}")]
    GeoJsonParse {
        context: String,
        #[source]
        source: geozero::error::GeozeroError,
    },

    #[error("GeoJSON feature has no geometry")]
    GeoJsonMissingGeometry,

    #[error("expected WKT, GeoJSON, or a .wkt, .geojson, .json, or .shp path: {input}")]
    InvalidGeometryInput { input: String },

    #[error("query polygon must have positive area")]
    NonPositivePolygonArea,

    #[error("query polygon crosses the antimeridian; split it at 180 degrees first")]
    AntimeridianCrossing,

    #[error("TIGER record does not contain a polygon")]
    NonPolygonalRecord,

    #[error("TIGER geometry is not polygonal")]
    NonPolygonalGeometry,

    #[error("TIGER geometry has no centroid")]
    MissingCentroid,

    #[error("TIGER geometry has zero or invalid area")]
    InvalidGeometryArea,

    #[error("progress bar error: {0}")]
    ProgressBar(String),

    #[error("{uri}: {source}")]
    Resource {
        uri: String,
        #[source]
        source: Box<TigerError>,
    },
}
