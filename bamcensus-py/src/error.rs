use bamcensus::BamcensusError;
use bamcensus_acs::AcsError;
use bamcensus_core::{GeoIdentifierError, SpatialError};
use bamcensus_lehd::LehdError;
use bamcensus_tiger::TigerError;
use pyo3::exceptions::{PyConnectionError, PyIOError, PyRuntimeError, PyValueError};
use pyo3::PyErr;

pub fn geo_identifier_err_to_py(err: GeoIdentifierError) -> PyErr {
    PyValueError::new_err(err.to_string())
}

pub fn spatial_err_to_py(err: SpatialError) -> PyErr {
    PyValueError::new_err(err.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PyErrorKind {
    Value,
    Io,
    Connection,
    Runtime,
}

impl PyErrorKind {
    fn into_py_err(self, msg: String) -> PyErr {
        match self {
            Self::Value => PyValueError::new_err(msg),
            Self::Io => PyIOError::new_err(msg),
            Self::Connection => PyConnectionError::new_err(msg),
            Self::Runtime => PyRuntimeError::new_err(msg),
        }
    }
}

pub fn classify_tiger_err(err: &TigerError) -> PyErrorKind {
    match err {
        TigerError::Core(_)
        | TigerError::Geoid(_)
        | TigerError::GeoIdentifier(_)
        | TigerError::Spatial(_)
        | TigerError::UnsupportedYear { .. }
        | TigerError::UnsupportedGeography { .. }
        | TigerError::WktParse { .. }
        | TigerError::GeoJsonParse { .. }
        | TigerError::GeoJsonMissingGeometry
        | TigerError::InvalidGeometryInput { .. }
        | TigerError::NonPositivePolygonArea
        | TigerError::AntimeridianCrossing => PyErrorKind::Value,
        TigerError::Io { .. } | TigerError::InvalidCachePath { .. } => PyErrorKind::Io,
        TigerError::HttpMiddleware { .. }
        | TigerError::Http { .. }
        | TigerError::HttpStatus { .. } => PyErrorKind::Connection,
        TigerError::Resource { source, .. } => classify_tiger_err(source),
        TigerError::Zip { .. }
        | TigerError::MissingZipEntry { .. }
        | TigerError::Shapefile { .. }
        | TigerError::Geozero { .. }
        | TigerError::MissingGeoidColumn { .. }
        | TigerError::EmptyGeoidField { .. }
        | TigerError::InvalidGeoidFieldType { .. }
        | TigerError::NonPolygonalRecord
        | TigerError::NonPolygonalGeometry
        | TigerError::MissingCentroid
        | TigerError::InvalidGeometryArea
        | TigerError::ProgressBar(_) => PyErrorKind::Runtime,
    }
}

pub fn tiger_err_to_py(err: TigerError) -> PyErr {
    classify_tiger_err(&err).into_py_err(err.to_string())
}

pub fn classify_acs_err(err: &AcsError) -> PyErrorKind {
    match err {
        AcsError::Core(_)
        | AcsError::Geoid(_)
        | AcsError::GeoIdentifier(_)
        | AcsError::UnknownAcsType { .. }
        | AcsError::DatasetUnavailable { .. }
        | AcsError::InvalidVariables { .. }
        | AcsError::ValueNotString { .. }
        | AcsError::ValueNotF64 { .. }
        | AcsError::NonNumericAggregationValue { .. }
        | AcsError::InvalidQuery(_) => PyErrorKind::Value,
        AcsError::Io { .. } => PyErrorKind::Io,
        AcsError::Http { .. } | AcsError::HttpMiddleware { .. } | AcsError::HttpStatus { .. } => {
            PyErrorKind::Connection
        }
        AcsError::NoContent { .. }
        | AcsError::JsonParse { .. }
        | AcsError::MissingVariablesObject { .. }
        | AcsError::ResponseNotArray
        | AcsError::MalformedHeader
        | AcsError::HeaderValueNotString { .. }
        | AcsError::HeaderMismatch { .. }
        | AcsError::RowNotArray { .. }
        | AcsError::RowTooShort { .. }
        | AcsError::RawGeoidNotString { .. }
        | AcsError::AggregationErrors { .. }
        | AcsError::ProgressBar(_) => PyErrorKind::Runtime,
    }
}

pub fn classify_lehd_err(err: &LehdError) -> PyErrorKind {
    match err {
        LehdError::Core(_)
        | LehdError::Geoid(_)
        | LehdError::UnknownWacSegment { .. }
        | LehdError::UnknownOdSegment { .. }
        | LehdError::UnsupportedEdition { .. }
        | LehdError::UnsupportedChecksums { .. }
        | LehdError::InvalidFallbackPolicy(_)
        | LehdError::UnavailableStateYear { .. }
        | LehdError::DataUnavailable { .. }
        | LehdError::ConflictingSourceYears { .. } => PyErrorKind::Value,
        LehdError::HttpMiddleware { .. }
        | LehdError::Http { .. }
        | LehdError::HttpStatus { .. } => PyErrorKind::Connection,
        LehdError::Csv { .. }
        | LehdError::ChecksumMissing { .. }
        | LehdError::InvalidChecksum { .. }
        | LehdError::ChecksumMismatch { .. }
        | LehdError::Io { .. }
        | LehdError::AggregationErrors { .. }
        | LehdError::ProgressBar(_) => PyErrorKind::Runtime,
    }
}

pub fn lehd_err_to_py(err: LehdError) -> PyErr {
    classify_lehd_err(&err).into_py_err(err.to_string())
}

pub fn classify_bamcensus_err(err: &BamcensusError) -> PyErrorKind {
    match err {
        BamcensusError::Core(_)
        | BamcensusError::Geoid(_)
        | BamcensusError::GeoIdentifier(_)
        | BamcensusError::Spatial(_)
        | BamcensusError::InvalidCliArgs(_)
        | BamcensusError::UnsupportedQuery(_) => PyErrorKind::Value,
        BamcensusError::Tiger(e) => classify_tiger_err(e),
        BamcensusError::Acs(e) => classify_acs_err(e),
        BamcensusError::Lehd(e) => classify_lehd_err(e),
        BamcensusError::Io { .. } => PyErrorKind::Io,
        BamcensusError::Join(_)
        | BamcensusError::Csv { .. }
        | BamcensusError::Json { .. }
        | BamcensusError::ProgressBar(_)
        | BamcensusError::Geozero(_)
        | BamcensusError::Shapefile { .. } => PyErrorKind::Runtime,
    }
}

pub fn bamcensus_err_to_py(err: BamcensusError) -> PyErr {
    classify_bamcensus_err(&err).into_py_err(err.to_string())
}

#[cfg(test)]
mod tests {
    use bamcensus_core::GeoidError;

    use super::*;

    #[test]
    fn maps_typed_errors_to_expected_python_exception_classes() {
        assert_eq!(
            classify_bamcensus_err(&BamcensusError::Geoid(GeoidError::UnsupportedLength {
                len: 3,
                value: "123".to_string(),
            })),
            PyErrorKind::Value
        );
        assert_eq!(
            classify_bamcensus_err(&BamcensusError::Io {
                context: "read failed".to_string(),
                source: std::io::Error::new(std::io::ErrorKind::NotFound, "missing"),
            }),
            PyErrorKind::Io
        );
        assert_eq!(
            classify_bamcensus_err(&BamcensusError::Tiger(Box::new(TigerError::HttpStatus {
                uri: "https://example.com".to_string(),
                status: 503,
            }))),
            PyErrorKind::Connection
        );
        assert_eq!(
            classify_bamcensus_err(&BamcensusError::Acs(Box::new(AcsError::MalformedHeader))),
            PyErrorKind::Runtime
        );
        if let Err(source) = serde_json::from_str::<serde_json::Value>("{") {
            assert_eq!(
                classify_acs_err(&AcsError::JsonParse {
                    url: "https://example.com".to_string(),
                    source,
                }),
                PyErrorKind::Runtime
            );
        }
    }
}
