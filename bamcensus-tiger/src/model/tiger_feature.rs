use bamcensus_core::model::identifier::GeoIdentifier;
use geo_types::Geometry;
use geozero::ColumnValue;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Typed attribute value parsed from a TIGER/Line DBF record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TigerFieldValue {
    String(String),
    Integer(i64),
    Float(f64),
    Bool(bool),
    Date(String),
    Null,
}

impl fmt::Display for TigerFieldValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(s) | Self::Date(s) => f.write_str(s),
            Self::Integer(i) => write!(f, "{i}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Null => Ok(()),
        }
    }
}

impl From<&ColumnValue<'_>> for TigerFieldValue {
    fn from(value: &ColumnValue<'_>) -> Self {
        match value {
            ColumnValue::Byte(v) => Self::Integer(i64::from(*v)),
            ColumnValue::UByte(v) => Self::Integer(i64::from(*v)),
            ColumnValue::Bool(v) => Self::Bool(*v),
            ColumnValue::Short(v) => Self::Integer(i64::from(*v)),
            ColumnValue::UShort(v) => Self::Integer(i64::from(*v)),
            ColumnValue::Int(v) => Self::Integer(i64::from(*v)),
            ColumnValue::UInt(v) => Self::Integer(i64::from(*v)),
            ColumnValue::Long(v) => Self::Integer(*v),
            ColumnValue::ULong(v) => i64::try_from(*v)
                .map(Self::Integer)
                .unwrap_or_else(|_| Self::String(v.to_string())),
            ColumnValue::Float(v) => Self::Float(f64::from(*v)),
            ColumnValue::Double(v) => Self::Float(*v),
            ColumnValue::String(s) | ColumnValue::Json(s) => Self::String((*s).to_string()),
            ColumnValue::DateTime(s) => Self::Date((*s).to_string()),
            ColumnValue::Binary(bytes) => Self::String(format!("<{} bytes>", bytes.len())),
        }
    }
}

/// Ordered map of TIGER/Line DBF attribute names to typed values.
pub type TigerAttributes = BTreeMap<String, TigerFieldValue>;

/// A TIGER/Line feature with its parsed geographic identifier, geometry, and optional DBF attributes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TigerFeature {
    pub geoid: GeoIdentifier,
    pub geometry: Geometry<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributes: Option<TigerAttributes>,
}
