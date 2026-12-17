use crate::error::TigerError;
use bamcensus_core::model::spatial::RegionFilter;
use geo_types::{Geometry, GeometryCollection};
use geozero::geo_types::GeoWriter;
use geozero::geojson::GeoJson;
use geozero::shp::ShpReader;
use geozero::wkt::Wkt;
use geozero::ToGeo;
use std::{fs, path::Path};

/// Read a polygonal region from inline WKT or GeoJSON, or a WKT, GeoJSON, or
/// shapefile path. Coordinates must already be longitude/latitude in EPSG:4269
/// or EPSG:4326; files are not reprojected.
pub fn parse_geometry_input(input: &str) -> Result<Geometry<f64>, TigerError> {
    let input = input.trim();
    let geometry = if input.starts_with('{') {
        parse_geojson(input)?
    } else if !input.to_ascii_lowercase().ends_with(".wkt")
        && !input.to_ascii_lowercase().ends_with(".geojson")
        && !input.to_ascii_lowercase().ends_with(".json")
        && !input.to_ascii_lowercase().ends_with(".shp")
        && (input
            .split_once('(')
            .is_some_and(|(prefix, _)| !prefix.contains(['/', '\\']))
            || input.to_ascii_uppercase().ends_with(" EMPTY"))
    {
        Wkt(input).to_geo().map_err(|source| TigerError::WktParse {
            context: "invalid WKT geometry".to_string(),
            source,
        })?
    } else {
        let path = Path::new(input);
        let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        match extension.to_ascii_lowercase().as_str() {
            "shp" => {
                let reader =
                    ShpReader::from_path(path).map_err(|source| TigerError::Shapefile {
                        context: format!("cannot open shapefile {}", path.display()),
                        source,
                    })?;
                let mut geo_writer = GeoWriter::new();
                for res in reader.iter_geometries(&mut geo_writer) {
                    res.map_err(|source| TigerError::Shapefile {
                        context: "cannot read shapefile".to_string(),
                        source,
                    })?;
                }
                geo_writer
                    .take_geometry()
                    .unwrap_or_else(|| Geometry::GeometryCollection(GeometryCollection(Vec::new())))
            }
            "wkt" => {
                let content = fs::read_to_string(path).map_err(|source| TigerError::Io {
                    context: format!("cannot read WKT file {}", path.display()),
                    source,
                })?;
                Wkt(content.trim())
                    .to_geo()
                    .map_err(|source| TigerError::WktParse {
                        context: format!("invalid WKT geometry in {}", path.display()),
                        source,
                    })?
            }
            "geojson" | "json" => {
                let content = fs::read_to_string(path).map_err(|source| TigerError::Io {
                    context: format!("cannot read GeoJSON file {}", path.display()),
                    source,
                })?;
                parse_geojson(&content)?
            }
            _ => {
                return Err(TigerError::InvalidGeometryInput {
                    input: input.to_string(),
                })
            }
        }
    };
    Ok(RegionFilter::normalize_geometry(geometry)?)
}

fn parse_geojson(input: &str) -> Result<Geometry<f64>, TigerError> {
    let geometry = GeoJson(input)
        .to_geo()
        .map_err(|source| TigerError::GeoJsonParse {
            context: "invalid GeoJSON".to_string(),
            source,
        })?;
    if matches!(&geometry, Geometry::GeometryCollection(gc) if gc.0.is_empty()) {
        return Err(TigerError::GeoJsonMissingGeometry);
    }
    Ok(geometry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wkt_geojson_and_file() {
        let wkt = "POLYGON ((0 0, 1 0, 1 1, 0 0))";
        assert!(matches!(
            parse_geometry_input(wkt).unwrap(),
            Geometry::Polygon(_)
        ));
        let json = r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{},"geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]}}]}"#;
        assert!(matches!(
            parse_geometry_input(json).unwrap(),
            Geometry::Polygon(_) | Geometry::MultiPolygon(_)
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.geojson");
        fs::write(&path, json).unwrap();
        assert!(parse_geometry_input(path.to_str().unwrap()).is_ok());
    }

    #[test]
    fn rejects_missing_or_non_polygonal_input() {
        assert!(parse_geometry_input("POINT (0 0)").is_err());
        assert!(
            parse_geometry_input(r#"{"type":"Feature","geometry":null,"properties":{}}"#).is_err()
        );
        assert!(parse_geometry_input("missing.wkt").is_err());
        assert!(parse_geometry_input("POLYGON EMPTY").is_err());
    }
}
