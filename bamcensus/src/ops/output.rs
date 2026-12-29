use crate::error::BamcensusError;
use crate::model::acs_tiger_output_row::AcsTigerOutputRow;
use crate::model::acs_tiger_row::AcsTigerRow;
use crate::model::lodes_od_tiger_row::LodesOdTigerRow;
use crate::model::lodes_tiger_output_row::LodesTigerOutputRow;
use crate::model::lodes_wac_tiger_row::LodesWacTigerRow;
use crate::model::od_join::OdJoin;
use crate::model::output::{
    features_from_tiger, pivot_acs_rows, pivot_lodes_od_rows, pivot_lodes_rows,
    resolve_tiger_column_name, OutputFeature, OutputFormat, OutputValue,
};
use bamcensus_core::model::identifier::{GeoIdentifier, HasGeoIdentifierString, HasGeoidString};
use bamcensus_tiger::model::TigerAttributes;
use geo::Geometry;
use geozero::geojson::GeoJsonWriter;
use geozero::{ColumnValue, FeatureProcessor, GeozeroGeometry, PropertyProcessor, ToWkt};
use shapefile::dbase::{FieldName, FieldValue, Record, TableWriterBuilder};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const MAX_DBF_FIELD_LEN: usize = 10;

/// Write joined ACS + TIGER rows in the requested [`OutputFormat`].
///
/// CSV preserves long format (one row per GEOID + ACS variable) and appends any
/// retained TIGER fields. GeoJSON and Shapefile pivot into wide format (one
/// feature per GEOID with ACS variables and TIGER fields as properties).
pub fn write_acs_output(
    rows: Vec<AcsTigerRow>,
    path: &Path,
    format: OutputFormat,
) -> Result<(), BamcensusError> {
    match format {
        OutputFormat::Csv => write_acs_csv(rows, path),
        OutputFormat::GeoJson => {
            let features = pivot_acs_rows(rows);
            write_geojson(&features, path)
        }
        OutputFormat::Shapefile => {
            let features = pivot_acs_rows(rows);
            write_shapefile(&features, path)
        }
    }
}

/// Write joined LODES WAC or RAC + TIGER rows in the requested [`OutputFormat`].
///
/// CSV preserves long format (one row per GEOID + LODES segment) and appends any
/// retained TIGER fields. GeoJSON and Shapefile pivot into wide format (one
/// feature per GEOID with LODES segments and TIGER fields as properties).
pub fn write_lodes_output(
    rows: Vec<LodesWacTigerRow>,
    path: &Path,
    format: OutputFormat,
) -> Result<(), BamcensusError> {
    match format {
        OutputFormat::Csv => write_lodes_csv(rows, path),
        OutputFormat::GeoJson => {
            let features = pivot_lodes_rows(rows);
            write_geojson(&features, path)
        }
        OutputFormat::Shapefile => {
            let features = pivot_lodes_rows(rows);
            write_shapefile(&features, path)
        }
    }
}

/// Write joined LODES OD + TIGER rows in the requested [`OutputFormat`].
pub fn write_lodes_od_output(
    rows: Vec<LodesOdTigerRow>,
    od_join: OdJoin,
    path: &Path,
    format: OutputFormat,
) -> Result<(), BamcensusError> {
    match format {
        OutputFormat::Csv => write_lodes_od_csv(rows, od_join, path),
        OutputFormat::GeoJson => {
            let features = pivot_lodes_od_rows(rows, od_join);
            write_geojson(&features, path)
        }
        OutputFormat::Shapefile => {
            if od_join == OdJoin::Both {
                return Err(BamcensusError::UnsupportedQuery(
                    "Shapefile output supports single-geometry OD joins (origin or destination), not both; use CSV or GeoJSON".to_string(),
                ));
            }
            let features = pivot_lodes_od_rows(rows, od_join);
            write_shapefile(&features, path)
        }
    }
}

/// Write TIGER polygon resolution results in the requested [`OutputFormat`].
pub fn write_tiger_output(
    rows: Vec<(GeoIdentifier, Geometry<f64>, Option<TigerAttributes>)>,
    path: Option<&Path>,
    format: OutputFormat,
) -> Result<(), BamcensusError> {
    match format {
        OutputFormat::Csv => write_tiger_csv(rows, path),
        OutputFormat::GeoJson => {
            let path = path.ok_or_else(|| {
                BamcensusError::InvalidCliArgs("GeoJSON output requires --output-file".to_string())
            })?;
            let features = features_from_tiger(rows);
            write_geojson(&features, path)
        }
        OutputFormat::Shapefile => {
            let path = path.ok_or_else(|| {
                BamcensusError::InvalidCliArgs(
                    "Shapefile output requires --output-file".to_string(),
                )
            })?;
            let features = features_from_tiger(rows);
            write_shapefile(&features, path)
        }
    }
}

fn write_acs_csv(rows: Vec<AcsTigerRow>, path: &Path) -> Result<(), BamcensusError> {
    let has_tiger_attrs = rows.iter().any(|r| r.tiger_attributes.is_some());
    let path_str = path.display().to_string();
    let mut writer = csv::WriterBuilder::new()
        .from_path(path)
        .map_err(|source| BamcensusError::Csv {
            context: format!("cannot open output CSV {path_str}"),
            source,
        })?;

    if !has_tiger_attrs {
        for row in rows {
            let out_row = AcsTigerOutputRow::try_from(row)?;
            writer
                .serialize(out_row)
                .map_err(|source| BamcensusError::Csv {
                    context: format!("cannot write row to {path_str}"),
                    source,
                })?;
        }
    } else {
        let reserved = ["geoid", "acs_field", "acs_value", "geometry"];
        let tiger_cols = collect_tiger_columns(
            rows.iter().filter_map(|r| r.tiger_attributes.as_ref()),
            &reserved,
        );
        let mut header: Vec<String> = reserved.iter().map(|s| (*s).to_string()).collect();
        header.extend(tiger_cols.iter().cloned());
        writer
            .write_record(&header)
            .map_err(|source| BamcensusError::Csv {
                context: format!("cannot write CSV header to {path_str}"),
                source,
            })?;

        for row in rows {
            let geoid = row.geoid.geo_identifier_string();
            let value_str = OutputValue::from(&row.acs_value.value).to_string();
            let wkt = row.geometry.to_wkt()?;
            let mut record = vec![geoid, row.acs_value.name, value_str, wkt];
            append_tiger_record_cells(
                &mut record,
                row.tiger_attributes.as_ref(),
                &tiger_cols,
                &reserved,
            );
            writer
                .write_record(&record)
                .map_err(|source| BamcensusError::Csv {
                    context: format!("cannot write row to {path_str}"),
                    source,
                })?;
        }
    }

    writer.flush().map_err(|source| BamcensusError::Io {
        context: format!("cannot flush output CSV {path_str}"),
        source,
    })?;
    Ok(())
}

fn write_lodes_csv(rows: Vec<LodesWacTigerRow>, path: &Path) -> Result<(), BamcensusError> {
    let has_tiger_attrs = rows.iter().any(|r| r.tiger_attributes.is_some());
    let path_str = path.display().to_string();
    let mut writer = csv::WriterBuilder::new()
        .from_path(path)
        .map_err(|source| BamcensusError::Csv {
            context: format!("cannot open output CSV {path_str}"),
            source,
        })?;

    if !has_tiger_attrs {
        for row in rows {
            let out_row = LodesTigerOutputRow::try_from(row)?;
            writer
                .serialize(out_row)
                .map_err(|source| BamcensusError::Csv {
                    context: format!("cannot write row to {path_str}"),
                    source,
                })?;
        }
    } else {
        let reserved = ["geoid", "lodes_field", "lodes_value", "geometry"];
        let tiger_cols = collect_tiger_columns(
            rows.iter().filter_map(|r| r.tiger_attributes.as_ref()),
            &reserved,
        );
        let mut header: Vec<String> = reserved.iter().map(|s| (*s).to_string()).collect();
        header.extend(tiger_cols.iter().cloned());
        writer
            .write_record(&header)
            .map_err(|source| BamcensusError::Csv {
                context: format!("cannot write CSV header to {path_str}"),
                source,
            })?;

        for row in rows {
            let geoid = row.geoid.geoid_string();
            let wkt = row.geometry.to_wkt()?;
            let mut record = vec![
                geoid,
                row.value.segment.to_string(),
                row.value.value.to_string(),
                wkt,
            ];
            append_tiger_record_cells(
                &mut record,
                row.tiger_attributes.as_ref(),
                &tiger_cols,
                &reserved,
            );
            writer
                .write_record(&record)
                .map_err(|source| BamcensusError::Csv {
                    context: format!("cannot write row to {path_str}"),
                    source,
                })?;
        }
    }

    writer.flush().map_err(|source| BamcensusError::Io {
        context: format!("cannot flush output CSV {path_str}"),
        source,
    })?;
    Ok(())
}

fn write_lodes_od_csv(
    rows: Vec<LodesOdTigerRow>,
    od_join: OdJoin,
    path: &Path,
) -> Result<(), BamcensusError> {
    let has_origin_attrs = rows.iter().any(|r| r.origin_tiger_attributes.is_some());
    let has_dest_attrs = rows
        .iter()
        .any(|r| r.destination_tiger_attributes.is_some());
    let path_str = path.display().to_string();
    let mut writer = csv::WriterBuilder::new()
        .from_path(path)
        .map_err(|source| BamcensusError::Csv {
            context: format!("cannot open output CSV {path_str}"),
            source,
        })?;

    let mut reserved = vec![
        "origin_geoid".to_string(),
        "destination_geoid".to_string(),
        "lodes_field".to_string(),
        "lodes_value".to_string(),
    ];
    if matches!(od_join, OdJoin::Origin | OdJoin::Both) {
        reserved.push("origin_geometry".to_string());
    }
    if matches!(od_join, OdJoin::Destination | OdJoin::Both) {
        reserved.push("destination_geometry".to_string());
    }
    let reserved_refs: Vec<&str> = reserved.iter().map(String::as_str).collect();

    let (orig_cols, dest_cols) = match od_join {
        OdJoin::Origin if has_origin_attrs => (
            collect_tiger_columns(
                rows.iter()
                    .filter_map(|r| r.origin_tiger_attributes.as_ref()),
                &reserved_refs,
            ),
            Vec::new(),
        ),
        OdJoin::Destination if has_dest_attrs => (
            Vec::new(),
            collect_tiger_columns(
                rows.iter()
                    .filter_map(|r| r.destination_tiger_attributes.as_ref()),
                &reserved_refs,
            ),
        ),
        OdJoin::Both => {
            let orig_prefixed: Vec<TigerAttributes> = rows
                .iter()
                .filter_map(|r| r.origin_tiger_attributes.as_ref())
                .map(|attrs| {
                    attrs
                        .iter()
                        .map(|(k, v)| (format!("origin_{k}"), v.clone()))
                        .collect()
                })
                .collect();
            let dest_prefixed: Vec<TigerAttributes> = rows
                .iter()
                .filter_map(|r| r.destination_tiger_attributes.as_ref())
                .map(|attrs| {
                    attrs
                        .iter()
                        .map(|(k, v)| (format!("destination_{k}"), v.clone()))
                        .collect()
                })
                .collect();
            (
                if has_origin_attrs {
                    collect_tiger_columns(orig_prefixed.iter(), &reserved_refs)
                } else {
                    Vec::new()
                },
                if has_dest_attrs {
                    collect_tiger_columns(dest_prefixed.iter(), &reserved_refs)
                } else {
                    Vec::new()
                },
            )
        }
        _ => (Vec::new(), Vec::new()),
    };

    let mut header = reserved.clone();
    header.extend(orig_cols.iter().cloned());
    header.extend(dest_cols.iter().cloned());
    writer
        .write_record(&header)
        .map_err(|source| BamcensusError::Csv {
            context: format!("cannot write CSV header to {path_str}"),
            source,
        })?;

    for row in rows {
        let mut record = vec![
            row.origin.geoid_string(),
            row.destination.geoid_string(),
            row.value.segment.to_string(),
            row.value.value.to_string(),
        ];
        if matches!(od_join, OdJoin::Origin | OdJoin::Both) {
            let wkt = match row.origin_geometry {
                Some(g) => g.to_wkt()?,
                None => String::new(),
            };
            record.push(wkt);
        }
        if matches!(od_join, OdJoin::Destination | OdJoin::Both) {
            let wkt = match row.destination_geometry {
                Some(g) => g.to_wkt()?,
                None => String::new(),
            };
            record.push(wkt);
        }
        if !orig_cols.is_empty() {
            let prefixed: Option<TigerAttributes> = if od_join == OdJoin::Both {
                row.origin_tiger_attributes.as_ref().map(|attrs| {
                    attrs
                        .iter()
                        .map(|(k, v)| (format!("origin_{k}"), v.clone()))
                        .collect()
                })
            } else {
                row.origin_tiger_attributes.clone()
            };
            append_tiger_record_cells(&mut record, prefixed.as_ref(), &orig_cols, &reserved_refs);
        }
        if !dest_cols.is_empty() {
            let prefixed: Option<TigerAttributes> = if od_join == OdJoin::Both {
                row.destination_tiger_attributes.as_ref().map(|attrs| {
                    attrs
                        .iter()
                        .map(|(k, v)| (format!("destination_{k}"), v.clone()))
                        .collect()
                })
            } else {
                row.destination_tiger_attributes.clone()
            };
            append_tiger_record_cells(&mut record, prefixed.as_ref(), &dest_cols, &reserved_refs);
        }
        writer
            .write_record(&record)
            .map_err(|source| BamcensusError::Csv {
                context: format!("cannot write row to {path_str}"),
                source,
            })?;
    }

    writer.flush().map_err(|source| BamcensusError::Io {
        context: format!("cannot flush output CSV {path_str}"),
        source,
    })?;
    Ok(())
}

fn write_tiger_csv(
    rows: Vec<(GeoIdentifier, Geometry<f64>, Option<TigerAttributes>)>,
    path: Option<&Path>,
) -> Result<(), BamcensusError> {
    let has_tiger_attrs = rows.iter().any(|(_, _, attrs)| attrs.is_some());
    let include_geometry = rows.iter().any(|(_, geom, _)| !is_empty_collection(geom));
    let reserved: Vec<&str> = if include_geometry {
        vec!["geoid", "geometry"]
    } else {
        vec!["geoid"]
    };
    let tiger_cols = if has_tiger_attrs {
        collect_tiger_columns(rows.iter().filter_map(|(_, _, a)| a.as_ref()), &reserved)
    } else {
        Vec::new()
    };

    let write_to =
        |writer: &mut csv::Writer<Box<dyn Write>>, label: &str| -> Result<(), BamcensusError> {
            let mut header: Vec<String> = reserved.iter().map(|s| (*s).to_string()).collect();
            header.extend(tiger_cols.iter().cloned());
            writer
                .write_record(&header)
                .map_err(|source| BamcensusError::Csv {
                    context: format!("cannot write CSV header to {label}"),
                    source,
                })?;
            for (geoid, geom, attrs) in &rows {
                let mut record = vec![geoid.geo_identifier_string()];
                if include_geometry {
                    record.push(geom.to_wkt()?);
                }
                if has_tiger_attrs {
                    append_tiger_record_cells(&mut record, attrs.as_ref(), &tiger_cols, &reserved);
                }
                writer
                    .write_record(&record)
                    .map_err(|source| BamcensusError::Csv {
                        context: format!("cannot write row to {label}"),
                        source,
                    })?;
            }
            writer.flush().map_err(|source| BamcensusError::Io {
                context: format!("cannot flush CSV {label}"),
                source,
            })?;
            Ok(())
        };

    match path {
        Some(p) => {
            let file = File::create(p).map_err(|source| BamcensusError::Io {
                context: format!("cannot create output CSV {}", p.display()),
                source,
            })?;
            let boxed: Box<dyn Write> = Box::new(BufWriter::new(file));
            let mut writer = csv::WriterBuilder::new().from_writer(boxed);
            write_to(&mut writer, &p.display().to_string())
        }
        None => {
            let boxed: Box<dyn Write> = Box::new(std::io::stdout());
            let mut writer = csv::WriterBuilder::new().from_writer(boxed);
            write_to(&mut writer, "stdout")
        }
    }
}

fn is_empty_collection(geom: &Geometry<f64>) -> bool {
    matches!(geom, Geometry::GeometryCollection(gc) if gc.0.is_empty())
}

fn collect_tiger_columns<'a>(
    attrs_iter: impl Iterator<Item = &'a TigerAttributes>,
    reserved: &[&str],
) -> Vec<String> {
    let empty = BTreeMap::new();
    let mut cols = BTreeSet::new();
    for attrs in attrs_iter {
        for key in attrs.keys() {
            cols.insert(resolve_tiger_column_name(key, &empty, reserved));
        }
    }
    cols.into_iter().collect()
}

fn append_tiger_record_cells(
    record: &mut Vec<String>,
    attrs: Option<&TigerAttributes>,
    tiger_cols: &[String],
    reserved: &[&str],
) {
    let empty = BTreeMap::new();
    let resolved_map: BTreeMap<String, String> = attrs
        .map(|a| {
            a.iter()
                .map(|(k, v)| {
                    (
                        resolve_tiger_column_name(k, &empty, reserved),
                        v.to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    for col in tiger_cols {
        record.push(resolved_map.get(col).cloned().unwrap_or_default());
    }
}

/// Write wide-format [`OutputFeature`]s as a GeoJSON `FeatureCollection` using `geozero`.
pub fn write_geojson(features: &[OutputFeature], path: &Path) -> Result<(), BamcensusError> {
    let file = File::create(path).map_err(|source| BamcensusError::Io {
        context: format!("cannot create GeoJSON output {}", path.display()),
        source,
    })?;
    let mut writer = GeoJsonWriter::new(BufWriter::new(file));
    writer.dataset_begin(None)?;
    for (idx, feature) in features.iter().enumerate() {
        writer.feature_begin(idx as u64)?;
        writer.geometry_begin()?;
        feature.geometry.process_geom(&mut writer)?;
        writer.geometry_end()?;
        writer.properties_begin()?;
        for (prop_idx, (key, val)) in feature.properties.iter().enumerate() {
            match val {
                OutputValue::String(s) => {
                    writer.property(prop_idx, key, &ColumnValue::String(s))?;
                }
                OutputValue::Integer(i) => {
                    writer.property(prop_idx, key, &ColumnValue::Long(*i))?;
                }
                OutputValue::Float(f) => {
                    writer.property(prop_idx, key, &ColumnValue::Double(*f))?;
                }
                OutputValue::Bool(b) => {
                    writer.property(prop_idx, key, &ColumnValue::Bool(*b))?;
                }
                OutputValue::Null => {
                    writer.property(prop_idx, key, &ColumnValue::Json("null"))?;
                }
            }
        }
        writer.properties_end()?;
        writer.feature_end(idx as u64)?;
    }
    writer.dataset_end()?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DbfColKind {
    Character(u8),
    Integer,
    Float,
    Logical,
}

/// Deterministically truncate and deduplicate column names to fit DBF's 10-character limit.
pub fn dbf_field_names(columns: &[String]) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    let mut result = Vec::with_capacity(columns.len());
    for col in columns {
        let sanitized: String = col
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base: String = if sanitized.is_empty() {
            "col".to_string()
        } else {
            sanitized.chars().take(MAX_DBF_FIELD_LEN).collect()
        };
        let mut candidate = base.clone();
        let mut suffix = 1usize;
        while used.contains(&candidate.to_ascii_lowercase()) {
            let suffix_str = format!("_{suffix}");
            let prefix_len = MAX_DBF_FIELD_LEN.saturating_sub(suffix_str.len());
            let prefix: String = base.chars().take(prefix_len).collect();
            candidate = format!("{prefix}{suffix_str}");
            suffix += 1;
        }
        used.insert(candidate.to_ascii_lowercase());
        result.push(candidate);
    }
    result
}

fn infer_dbf_columns(features: &[OutputFeature]) -> Vec<(String, DbfColKind)> {
    let mut keys = BTreeSet::new();
    let mut has_geoid = false;
    for feature in features {
        for key in feature.properties.keys() {
            if key == "geoid" {
                has_geoid = true;
            } else {
                keys.insert(key.clone());
            }
        }
    }
    let mut ordered = Vec::new();
    if has_geoid || features.is_empty() {
        ordered.push("geoid".to_string());
    }
    ordered.extend(keys);

    ordered
        .into_iter()
        .map(|key| {
            let mut has_bool = false;
            let mut has_int = false;
            let mut has_float = false;
            let mut has_str = false;
            let mut max_str_len = 1usize;

            for feature in features {
                if let Some(val) = feature.properties.get(&key) {
                    match val {
                        OutputValue::Bool(_) => has_bool = true,
                        OutputValue::Integer(_) => has_int = true,
                        OutputValue::Float(_) => has_float = true,
                        OutputValue::String(s) => {
                            has_str = true;
                            max_str_len = max_str_len.max(s.len());
                        }
                        OutputValue::Null => {}
                    }
                    if matches!(
                        val,
                        OutputValue::Bool(_) | OutputValue::Integer(_) | OutputValue::Float(_)
                    ) {
                        max_str_len = max_str_len.max(val.to_string().len());
                    }
                }
            }

            let kind = if has_str || (has_bool && (has_int || has_float)) {
                DbfColKind::Character(max_str_len.clamp(1, 254) as u8)
            } else if has_float {
                DbfColKind::Float
            } else if has_int {
                DbfColKind::Integer
            } else if has_bool {
                DbfColKind::Logical
            } else {
                DbfColKind::Character(1)
            };

            (key, kind)
        })
        .collect()
}

/// Write wide-format [`OutputFeature`]s as an ESRI Shapefile (`.shp`, `.shx`, `.dbf`).
///
/// Both `Polygon` and `MultiPolygon` geometries are written as `shapefile::Polygon`
/// so mixed polygonal collections remain valid in a single Shapefile.
pub fn write_shapefile(features: &[OutputFeature], path: &Path) -> Result<(), BamcensusError> {
    let columns = infer_dbf_columns(features);
    let orig_names: Vec<String> = columns.iter().map(|(k, _)| k.clone()).collect();
    let dbf_names = dbf_field_names(&orig_names);

    let mut table_builder = TableWriterBuilder::new();
    for ((_, kind), dbf_name) in columns.iter().zip(dbf_names.iter()) {
        let field_name = FieldName::try_from(dbf_name.as_str()).map_err(|msg| {
            BamcensusError::UnsupportedQuery(format!("invalid DBF field name '{dbf_name}': {msg}"))
        })?;
        table_builder = match kind {
            DbfColKind::Character(len) => table_builder.add_character_field(field_name, *len),
            DbfColKind::Integer => table_builder.add_numeric_field(field_name, 18, 0),
            DbfColKind::Float => table_builder.add_numeric_field(field_name, 18, 6),
            DbfColKind::Logical => table_builder.add_logical_field(field_name),
        };
    }

    let mut writer = shapefile::Writer::from_path(path, table_builder).map_err(|source| {
        BamcensusError::Shapefile {
            context: format!("cannot create Shapefile {}", path.display()),
            source,
        }
    })?;

    for feature in features {
        let shape = match &feature.geometry {
            Geometry::Polygon(p) => shapefile::Polygon::from(p.clone()),
            Geometry::MultiPolygon(mp) => shapefile::Polygon::from(mp.clone()),
            other => {
                return Err(BamcensusError::UnsupportedQuery(format!(
                    "Shapefile output requires Polygon or MultiPolygon geometry, found {other:?}"
                )))
            }
        };

        let mut record = Record::default();
        for ((orig_key, kind), dbf_name) in columns.iter().zip(dbf_names.iter()) {
            let field_val = match (feature.properties.get(orig_key), kind) {
                (None | Some(OutputValue::Null), DbfColKind::Character(_)) => {
                    FieldValue::Character(None)
                }
                (None | Some(OutputValue::Null), DbfColKind::Integer | DbfColKind::Float) => {
                    FieldValue::Numeric(None)
                }
                (None | Some(OutputValue::Null), DbfColKind::Logical) => FieldValue::Logical(None),
                (Some(val), DbfColKind::Character(_)) => {
                    let mut s = val.to_string();
                    if s.len() > 254 {
                        s.truncate(254);
                    }
                    FieldValue::Character(Some(s))
                }
                (Some(OutputValue::Integer(i)), DbfColKind::Integer | DbfColKind::Float) => {
                    FieldValue::Numeric(Some(*i as f64))
                }
                (Some(OutputValue::Float(f)), DbfColKind::Float | DbfColKind::Integer) => {
                    FieldValue::Numeric(Some(*f))
                }
                (Some(OutputValue::Bool(b)), DbfColKind::Logical) => FieldValue::Logical(Some(*b)),
                (Some(val), _) => FieldValue::Character(Some(val.to_string())),
            };
            record.insert(dbf_name.clone(), field_val);
        }

        writer
            .write_shape_and_record(&shape, &record)
            .map_err(|source| BamcensusError::Shapefile {
                context: format!("cannot write Shapefile record to {}", path.display()),
                source,
            })?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamcensus_acs::model::AcsValue;
    use bamcensus_tiger::model::TigerFieldValue;
    use geo::{polygon, MultiPolygon};

    fn sample_acs_rows() -> Vec<AcsTigerRow> {
        let g1 = GeoIdentifier::try_from("08031").unwrap();
        let g2 = GeoIdentifier::try_from("08059").unwrap();
        let poly1 = Geometry::Polygon(polygon![
            (x: -105.0, y: 39.0),
            (x: -104.0, y: 39.0),
            (x: -104.0, y: 40.0),
            (x: -105.0, y: 39.0),
        ]);
        let poly2 = Geometry::MultiPolygon(MultiPolygon::new(vec![polygon![
            (x: -105.5, y: 39.0),
            (x: -105.0, y: 39.0),
            (x: -105.0, y: 40.0),
            (x: -105.5, y: 39.0),
        ]]));

        let mut attrs1 = TigerAttributes::new();
        attrs1.insert(
            "GEOID".to_string(),
            TigerFieldValue::String("08031".to_string()),
        );
        attrs1.insert(
            "NAME".to_string(),
            TigerFieldValue::String("Denver".to_string()),
        );
        attrs1.insert("ALAND".to_string(), TigerFieldValue::Integer(397_000_000));

        let mut attrs2 = TigerAttributes::new();
        attrs2.insert(
            "GEOID".to_string(),
            TigerFieldValue::String("08059".to_string()),
        );
        attrs2.insert(
            "NAME".to_string(),
            TigerFieldValue::String("Jefferson".to_string()),
        );
        attrs2.insert("ALAND".to_string(), TigerFieldValue::Integer(1_979_000_000));

        vec![
            AcsTigerRow::new(
                g1.clone(),
                AcsValue {
                    name: "NAME".to_string(),
                    value: serde_json::json!("Denver County, Colorado"),
                },
                poly1.clone(),
            )
            .with_tiger_attributes(Some(attrs1.clone())),
            AcsTigerRow::new(
                g1,
                AcsValue {
                    name: "B01001_001E".to_string(),
                    value: serde_json::json!(715522),
                },
                poly1,
            )
            .with_tiger_attributes(Some(attrs1)),
            AcsTigerRow::new(
                g2.clone(),
                AcsValue {
                    name: "NAME".to_string(),
                    value: serde_json::json!("Jefferson County, Colorado"),
                },
                poly2.clone(),
            )
            .with_tiger_attributes(Some(attrs2.clone())),
            AcsTigerRow::new(
                g2,
                AcsValue {
                    name: "B01001_001E".to_string(),
                    value: serde_json::json!(582910),
                },
                poly2,
            )
            .with_tiger_attributes(Some(attrs2)),
        ]
    }

    #[test]
    fn output_format_resolves_explicit_and_extensions() {
        assert_eq!(OutputFormat::resolve(None, None), OutputFormat::Csv);
        assert_eq!(
            OutputFormat::resolve(None, Some("out.geojson")),
            OutputFormat::GeoJson
        );
        assert_eq!(
            OutputFormat::resolve(None, Some("out.json")),
            OutputFormat::GeoJson
        );
        assert_eq!(
            OutputFormat::resolve(None, Some("out.shp")),
            OutputFormat::Shapefile
        );
        assert_eq!(
            OutputFormat::resolve(Some(OutputFormat::GeoJson), Some("out.csv")),
            OutputFormat::GeoJson
        );
    }

    #[test]
    fn dbf_field_names_truncate_and_deduplicate() {
        let cols = vec![
            "geoid".to_string(),
            "B01001_001E".to_string(),
            "B01001_002E".to_string(),
            "B01001_003E".to_string(),
        ];
        let dbf = dbf_field_names(&cols);
        assert_eq!(dbf.len(), 4);
        assert!(dbf.iter().all(|name| name.len() <= MAX_DBF_FIELD_LEN));
        let unique: HashSet<&str> = dbf.iter().map(String::as_str).collect();
        assert_eq!(unique.len(), 4);
    }

    #[test]
    fn writes_wide_geojson_and_shapefile_and_long_csv_with_tiger_fields() {
        let dir = tempfile::tempdir().unwrap();

        // 1. Long CSV with collision-safe TIGER fields
        let csv_path = dir.path().join("acs.csv");
        write_acs_output(sample_acs_rows(), &csv_path, OutputFormat::Csv).unwrap();
        let csv_text = std::fs::read_to_string(&csv_path).unwrap();
        let first_line = csv_text.lines().next().unwrap();
        assert!(first_line.contains("geoid,acs_field,acs_value,geometry"));
        assert!(first_line.contains("ALAND"));
        assert!(first_line.contains("tiger_GEOID"));
        assert!(csv_text.contains("397000000"));

        // 2. Wide GeoJSON (1 feature per GEOID)
        let geojson_path = dir.path().join("acs.geojson");
        write_acs_output(sample_acs_rows(), &geojson_path, OutputFormat::GeoJson).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&geojson_path).unwrap()).unwrap();
        assert_eq!(parsed["type"], "FeatureCollection");
        let features = parsed["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert_eq!(features[0]["properties"]["geoid"], "08031");
        assert_eq!(features[0]["properties"]["B01001_001E"], 715522);
        assert_eq!(features[0]["properties"]["NAME"], "Denver County, Colorado");
        assert_eq!(features[0]["properties"]["tiger_NAME"], "Denver");
        assert_eq!(features[0]["properties"]["ALAND"], 397_000_000);

        // 3. Wide Shapefile (mixed Polygon + MultiPolygon, DBF 10-char truncation)
        let shp_path = dir.path().join("acs.shp");
        write_acs_output(sample_acs_rows(), &shp_path, OutputFormat::Shapefile).unwrap();
        assert!(shp_path.exists());
        assert!(shp_path.with_extension("dbf").exists());
        assert!(shp_path.with_extension("shx").exists());

        let mut reader = shapefile::Reader::from_path(&shp_path).unwrap();
        let records = reader
            .read_as::<shapefile::Polygon, shapefile::dbase::Record>()
            .unwrap();
        assert_eq!(records.len(), 2);
    }

    #[test]
    fn writes_od_csv_geojson_and_rejects_both_for_shapefile() {
        use bamcensus_core::model::identifier::Geoid;
        use bamcensus_lehd::model::{OdJobSegment, OdValue};

        let dir = tempfile::tempdir().unwrap();
        let orig = Geoid::try_from("08059").unwrap();
        let dest = Geoid::try_from("08031").unwrap();
        let poly = Geometry::Polygon(polygon![
            (x: -105.0, y: 39.0),
            (x: -104.0, y: 39.0),
            (x: -104.0, y: 40.0),
            (x: -105.0, y: 39.0),
        ]);
        let mut attrs = TigerAttributes::new();
        attrs.insert(
            "NAME".to_string(),
            TigerFieldValue::String("Test".to_string()),
        );
        let rows = vec![
            LodesOdTigerRow::new(orig, dest, OdValue::new(OdJobSegment::S000, 42.0))
                .with_origin_geometry(Some(poly.clone()))
                .with_destination_geometry(Some(poly))
                .with_origin_tiger_attributes(Some(attrs.clone()))
                .with_destination_tiger_attributes(Some(attrs)),
        ];

        let csv_path = dir.path().join("od_both.csv");
        write_lodes_od_output(rows.clone(), OdJoin::Both, &csv_path, OutputFormat::Csv).unwrap();
        let csv_text = std::fs::read_to_string(&csv_path).unwrap();
        assert!(csv_text.contains("origin_geoid,destination_geoid,lodes_field,lodes_value,origin_geometry,destination_geometry,origin_NAME,destination_NAME"));

        let geojson_path = dir.path().join("od_both.geojson");
        write_lodes_od_output(
            rows.clone(),
            OdJoin::Both,
            &geojson_path,
            OutputFormat::GeoJson,
        )
        .unwrap();
        let gj: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&geojson_path).unwrap()).unwrap();
        assert_eq!(gj["features"][0]["geometry"]["type"], "GeometryCollection");
        assert_eq!(gj["features"][0]["properties"]["S000"], 42);

        let shp_both_path = dir.path().join("od_both.shp");
        let err = write_lodes_od_output(
            rows.clone(),
            OdJoin::Both,
            &shp_both_path,
            OutputFormat::Shapefile,
        )
        .unwrap_err();
        assert!(err.to_string().contains("single-geometry"));

        let shp_dest_path = dir.path().join("od_dest.shp");
        write_lodes_od_output(
            rows,
            OdJoin::Destination,
            &shp_dest_path,
            OutputFormat::Shapefile,
        )
        .unwrap();
        assert!(shp_dest_path.exists());
    }
}
