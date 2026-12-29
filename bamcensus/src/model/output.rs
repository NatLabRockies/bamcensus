use crate::model::acs_tiger_row::AcsTigerRow;
use crate::model::lodes_od_tiger_row::LodesOdTigerRow;
use crate::model::lodes_wac_tiger_row::LodesWacTigerRow;
use crate::model::od_join::OdJoin;
use bamcensus_core::model::identifier::{GeoIdentifier, HasGeoIdentifierString, HasGeoidString};
use bamcensus_tiger::model::{TigerAttributes, TigerFieldValue};
use clap::ValueEnum;
use geo::{Geometry, GeometryCollection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;

/// Supported output file formats for joined Census + TIGER datasets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Csv,
    #[value(alias = "geojson")]
    GeoJson,
    #[value(alias = "shp")]
    Shapefile,
}

impl OutputFormat {
    /// Infer output format from a file path's extension, if recognized.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "csv" => Some(Self::Csv),
            "geojson" | "json" => Some(Self::GeoJson),
            "shp" => Some(Self::Shapefile),
            _ => None,
        }
    }

    /// Resolve the effective output format from an explicit flag and/or output file path.
    pub fn resolve(explicit: Option<Self>, output_file: Option<&str>) -> Self {
        if let Some(fmt) = explicit {
            return fmt;
        }
        if let Some(path) = output_file {
            if let Some(fmt) = Self::from_path(Path::new(path)) {
                return fmt;
            }
        }
        Self::Csv
    }

    /// Default file extension for this output format.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::GeoJson => "geojson",
            Self::Shapefile => "shp",
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.extension())
    }
}

/// Typed property value in an [`OutputFeature`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OutputValue {
    String(String),
    Integer(i64),
    Float(f64),
    Bool(bool),
    Null,
}

impl fmt::Display for OutputValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(s) => f.write_str(s),
            Self::Integer(i) => write!(f, "{i}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Null => Ok(()),
        }
    }
}

impl From<&TigerFieldValue> for OutputValue {
    fn from(value: &TigerFieldValue) -> Self {
        match value {
            TigerFieldValue::String(s) | TigerFieldValue::Date(s) => Self::String(s.clone()),
            TigerFieldValue::Integer(i) => Self::Integer(*i),
            TigerFieldValue::Float(f) => Self::Float(*f),
            TigerFieldValue::Bool(b) => Self::Bool(*b),
            TigerFieldValue::Null => Self::Null,
        }
    }
}

impl From<&serde_json::Value> for OutputValue {
    fn from(value: &serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(b) => Self::Bool(*b),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Integer(i)
                } else if let Some(f) = n.as_f64() {
                    Self::Float(f)
                } else {
                    Self::String(n.to_string())
                }
            }
            serde_json::Value::String(s) => Self::String(s.clone()),
            other => Self::String(other.to_string()),
        }
    }
}

/// Wide-format geospatial feature intermediate representation for GeoJSON and Shapefile output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputFeature {
    pub geoid: String,
    pub geometry: Geometry<f64>,
    pub properties: BTreeMap<String, OutputValue>,
}

/// Resolve a TIGER attribute key without overwriting existing or reserved columns.
pub fn resolve_tiger_column_name(
    key: &str,
    existing: &BTreeMap<String, OutputValue>,
    reserved: &[&str],
) -> String {
    let collides =
        existing.contains_key(key) || reserved.iter().any(|res| res.eq_ignore_ascii_case(key));
    if !collides {
        return key.to_string();
    }
    let prefixed = format!("tiger_{key}");
    if !existing.contains_key(&prefixed)
        && !reserved
            .iter()
            .any(|res| res.eq_ignore_ascii_case(&prefixed))
    {
        return prefixed;
    }
    let mut suffix = 1usize;
    loop {
        let candidate = format!("{prefixed}_{suffix}");
        if !existing.contains_key(&candidate)
            && !reserved
                .iter()
                .any(|res| res.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        suffix += 1;
    }
}

fn merge_tiger_attributes(
    properties: &mut BTreeMap<String, OutputValue>,
    attrs: &TigerAttributes,
    reserved: &[&str],
) {
    for (key, value) in attrs {
        let col = resolve_tiger_column_name(key, properties, reserved);
        properties.insert(col, OutputValue::from(value));
    }
}

/// Pivot long-format [`AcsTigerRow`]s into wide-format [`OutputFeature`]s (one feature per identifier).
pub fn pivot_acs_rows(rows: Vec<AcsTigerRow>) -> Vec<OutputFeature> {
    let mut features: Vec<OutputFeature> = Vec::new();
    let mut index_by_geoid: HashMap<GeoIdentifier, usize> = HashMap::new();
    let mut tiger_by_idx: Vec<Option<TigerAttributes>> = Vec::new();

    for row in rows {
        let tiger_attrs = row.tiger_attributes;
        let idx = if let Some(&idx) = index_by_geoid.get(&row.geoid) {
            if tiger_by_idx[idx].is_none() {
                tiger_by_idx[idx] = tiger_attrs;
            }
            idx
        } else {
            let idx = features.len();
            let geoid_str = row.geoid.geo_identifier_string();
            let mut properties = BTreeMap::new();
            properties.insert("geoid".to_string(), OutputValue::String(geoid_str.clone()));
            features.push(OutputFeature {
                geoid: geoid_str,
                geometry: row.geometry,
                properties,
            });
            tiger_by_idx.push(tiger_attrs);
            index_by_geoid.insert(row.geoid, idx);
            idx
        };

        features[idx]
            .properties
            .insert(row.acs_value.name, OutputValue::from(&row.acs_value.value));
    }

    for (feature, attrs) in features.iter_mut().zip(tiger_by_idx) {
        if let Some(attrs) = attrs {
            merge_tiger_attributes(&mut feature.properties, &attrs, &["geoid"]);
        }
    }

    features
}

/// Pivot long-format [`LodesWacTigerRow`]s into wide-format [`OutputFeature`]s (one feature per GEOID).
pub fn pivot_lodes_rows(rows: Vec<LodesWacTigerRow>) -> Vec<OutputFeature> {
    let mut features: Vec<OutputFeature> = Vec::new();
    let mut index_by_geoid: HashMap<String, usize> = HashMap::new();
    let mut tiger_by_idx: Vec<Option<TigerAttributes>> = Vec::new();

    for row in rows {
        let geoid = row.geoid.geoid_string();
        let tiger_attrs = row.tiger_attributes;
        let idx = if let Some(&idx) = index_by_geoid.get(&geoid) {
            if tiger_by_idx[idx].is_none() {
                tiger_by_idx[idx] = tiger_attrs;
            }
            idx
        } else {
            let idx = features.len();
            let mut properties = BTreeMap::new();
            properties.insert("geoid".to_string(), OutputValue::String(geoid.clone()));
            features.push(OutputFeature {
                geoid: geoid.clone(),
                geometry: row.geometry,
                properties,
            });
            tiger_by_idx.push(tiger_attrs);
            index_by_geoid.insert(geoid, idx);
            idx
        };

        let raw = row.value.value;
        let val = if raw.is_finite()
            && raw.fract() == 0.0
            && raw >= i64::MIN as f64
            && raw <= i64::MAX as f64
        {
            OutputValue::Integer(raw as i64)
        } else {
            OutputValue::Float(raw)
        };
        features[idx]
            .properties
            .insert(row.value.segment.to_string(), val);
    }

    for (feature, attrs) in features.iter_mut().zip(tiger_by_idx) {
        if let Some(attrs) = attrs {
            merge_tiger_attributes(&mut feature.properties, &attrs, &["geoid"]);
        }
    }

    features
}

/// Pivot long-format [`LodesOdTigerRow`]s into wide-format [`OutputFeature`]s (one feature per `(origin, destination)` pair).
pub fn pivot_lodes_od_rows(rows: Vec<LodesOdTigerRow>, od_join: OdJoin) -> Vec<OutputFeature> {
    let mut features: Vec<OutputFeature> = Vec::new();
    let mut index_by_pair: HashMap<(String, String), usize> = HashMap::new();
    let mut attrs_by_idx: Vec<(Option<TigerAttributes>, Option<TigerAttributes>)> = Vec::new();

    for row in rows {
        let orig = row.origin.geoid_string();
        let dest = row.destination.geoid_string();
        let key = (orig.clone(), dest.clone());
        let orig_attrs = row.origin_tiger_attributes;
        let dest_attrs = row.destination_tiger_attributes;

        let idx = if let Some(&idx) = index_by_pair.get(&key) {
            if attrs_by_idx[idx].0.is_none() {
                attrs_by_idx[idx].0 = orig_attrs;
            }
            if attrs_by_idx[idx].1.is_none() {
                attrs_by_idx[idx].1 = dest_attrs;
            }
            idx
        } else {
            let idx = features.len();
            let mut properties = BTreeMap::new();
            properties.insert(
                "origin_geoid".to_string(),
                OutputValue::String(orig.clone()),
            );
            properties.insert(
                "destination_geoid".to_string(),
                OutputValue::String(dest.clone()),
            );
            let geometry = match od_join {
                OdJoin::Origin => row
                    .origin_geometry
                    .unwrap_or_else(|| Geometry::GeometryCollection(GeometryCollection::empty())),
                OdJoin::Destination => row
                    .destination_geometry
                    .unwrap_or_else(|| Geometry::GeometryCollection(GeometryCollection::empty())),
                OdJoin::Both => {
                    let mut geoms = Vec::new();
                    if let Some(g) = row.origin_geometry {
                        geoms.push(g);
                    }
                    if let Some(g) = row.destination_geometry {
                        geoms.push(g);
                    }
                    Geometry::GeometryCollection(GeometryCollection::new_from(geoms))
                }
            };
            let feature_geoid = match od_join {
                OdJoin::Origin => orig,
                OdJoin::Destination => dest,
                OdJoin::Both => format!("{orig}_{dest}"),
            };
            features.push(OutputFeature {
                geoid: feature_geoid,
                geometry,
                properties,
            });
            attrs_by_idx.push((orig_attrs, dest_attrs));
            index_by_pair.insert(key, idx);
            idx
        };

        let raw = row.value.value;
        let val = if raw.is_finite()
            && raw.fract() == 0.0
            && raw >= i64::MIN as f64
            && raw <= i64::MAX as f64
        {
            OutputValue::Integer(raw as i64)
        } else {
            OutputValue::Float(raw)
        };
        features[idx]
            .properties
            .insert(row.value.segment.to_string(), val);
    }

    let reserved = ["origin_geoid", "destination_geoid"];
    for (feature, (orig_attrs, dest_attrs)) in features.iter_mut().zip(attrs_by_idx) {
        match od_join {
            OdJoin::Origin => {
                if let Some(attrs) = orig_attrs {
                    merge_tiger_attributes(&mut feature.properties, &attrs, &reserved);
                }
            }
            OdJoin::Destination => {
                if let Some(attrs) = dest_attrs {
                    merge_tiger_attributes(&mut feature.properties, &attrs, &reserved);
                }
            }
            OdJoin::Both => {
                if let Some(attrs) = orig_attrs {
                    let prefixed: TigerAttributes = attrs
                        .into_iter()
                        .map(|(k, v)| (format!("origin_{k}"), v))
                        .collect();
                    merge_tiger_attributes(&mut feature.properties, &prefixed, &reserved);
                }
                if let Some(attrs) = dest_attrs {
                    let prefixed: TigerAttributes = attrs
                        .into_iter()
                        .map(|(k, v)| (format!("destination_{k}"), v))
                        .collect();
                    merge_tiger_attributes(&mut feature.properties, &prefixed, &reserved);
                }
            }
        }
    }

    features
}

/// Build wide-format [`OutputFeature`]s from TIGER geometries and optional attributes.
pub fn features_from_tiger(
    rows: Vec<(GeoIdentifier, Geometry<f64>, Option<TigerAttributes>)>,
) -> Vec<OutputFeature> {
    rows.into_iter()
        .map(|(geoid, geometry, attrs)| {
            let geoid_str = geoid.geo_identifier_string();
            let mut properties = BTreeMap::new();
            properties.insert("geoid".to_string(), OutputValue::String(geoid_str.clone()));
            if let Some(attrs) = attrs {
                merge_tiger_attributes(&mut properties, &attrs, &["geoid"]);
            }
            OutputFeature {
                geoid: geoid_str,
                geometry,
                properties,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamcensus_acs::model::AcsValue;
    use geo::polygon;

    #[test]
    fn pivot_acs_rows_keeps_colliding_bare_codes_separate_by_type() {
        let poly_county = Geometry::Polygon(polygon![
            (x: 0.0, y: 0.0), (x: 1.0, y: 0.0), (x: 0.0, y: 1.0), (x: 0.0, y: 0.0)
        ]);
        let poly_zcta = Geometry::Polygon(polygon![
            (x: 10.0, y: 10.0), (x: 11.0, y: 10.0), (x: 10.0, y: 11.0), (x: 10.0, y: 10.0)
        ]);
        let rows = vec![
            AcsTigerRow::new(
                GeoIdentifier::try_from("county=01001").unwrap(),
                AcsValue::new("B01003_001E".to_string(), serde_json::json!(59000)),
                poly_county,
            ),
            AcsTigerRow::new(
                GeoIdentifier::try_from("zcta=01001").unwrap(),
                AcsValue::new("B01003_001E".to_string(), serde_json::json!(17000)),
                poly_zcta,
            ),
        ];

        let pivoted = pivot_acs_rows(rows);
        assert_eq!(pivoted.len(), 2);
        assert_eq!(pivoted[0].geoid, "01001");
        assert_eq!(
            pivoted[0].properties.get("B01003_001E"),
            Some(&OutputValue::Integer(59000))
        );
        assert_eq!(pivoted[1].geoid, "01001");
        assert_eq!(
            pivoted[1].properties.get("B01003_001E"),
            Some(&OutputValue::Integer(17000))
        );
    }
}
