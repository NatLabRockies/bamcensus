use super::region_args::RegionCliArgs;
use crate::error::BamcensusError;
use bamcensus_core::model::identifier::{GeoidType, HasGeoidString};
use bamcensus_core::ops::http::RetryClient;
use bamcensus_tiger::model::TigerResourceBuilder;
use bamcensus_tiger::ops::geometry_io::parse_geometry_input;
use bamcensus_tiger::ops::spatial_resolver;
use clap::Parser;
use geozero::ToWkt;
use serde::Serialize;

#[derive(Parser, Debug)]
#[command(author, version, about = "Resolve a polygon to matching TIGER/Line GEOIDs", long_about = None)]
pub struct TigerAppCli {
    /// polygonal query region (inline WKT/GeoJSON, or path to .wkt, .geojson, .json, or .shp file)
    #[arg(long)]
    pub polygon: String,
    /// target geospatial resolution (state, county, county-subdivision, place, census-tract, block-group, block)
    #[arg(short, long, alias = "aggregation")]
    pub output_resolution: GeoidType,
    /// TIGER/Line vintage year
    #[arg(long)]
    pub year: u64,
    /// spatial predicate for polygon queries: intersects, centroid-within, within, or area-overlap[:fraction]
    #[arg(long, default_value = "intersects")]
    pub spatial_predicate: String,
    /// minimum overlap fraction in (0, 1] when --spatial-predicate is area-overlap
    #[arg(long)]
    pub min_overlap: Option<f64>,
    /// include WKT geometry column in output
    #[arg(long, default_value_t = false)]
    pub include_geometry: bool,
    /// optional CSV file path to write results; prints to stdout if omitted
    #[arg(long)]
    pub output_file: Option<String>,
    /// maximum number of concurrent TIGER/Line downloads (defaults to 8)
    #[arg(long)]
    pub max_concurrency: Option<std::num::NonZeroUsize>,
    /// maximum number of retries for transient HTTP and streaming failures (defaults to 3)
    #[arg(long)]
    pub max_retries: Option<u32>,
}

#[derive(Serialize)]
struct TigerGeoidRow {
    geoid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    geometry: Option<String>,
}

impl TigerAppCli {
    pub async fn run(&self) -> Result<(), BamcensusError> {
        let region_args = RegionCliArgs {
            geoids: None,
            polygon: Some(self.polygon.clone()),
            spatial_predicate: self.spatial_predicate.clone(),
            min_overlap: self.min_overlap,
        };
        let predicate = region_args.parse_predicate()?;
        let geometry = parse_geometry_input(&self.polygon)?;
        let builder = TigerResourceBuilder::new(self.year)?;
        let client = RetryClient::builder()
            .with_optional_max_retries(self.max_retries)
            .build();
        let resolved = spatial_resolver::resolve_polygon(
            &client,
            &builder,
            &geometry,
            self.output_resolution,
            predicate,
            self.max_concurrency,
        )
        .await?;

        let rows: Vec<TigerGeoidRow> = resolved
            .matched_geometries
            .into_iter()
            .map(|(geoid, geom)| {
                let geometry = if self.include_geometry {
                    Some(geom.to_wkt()?)
                } else {
                    None
                };
                Ok(TigerGeoidRow {
                    geoid: geoid.geoid_string(),
                    geometry,
                })
            })
            .collect::<Result<Vec<_>, BamcensusError>>()?;

        match &self.output_file {
            Some(path) => {
                let mut writer = csv::WriterBuilder::new()
                    .from_path(path)
                    .map_err(|source| BamcensusError::Csv {
                        context: format!("cannot open output CSV {path}"),
                        source,
                    })?;
                for row in &rows {
                    writer
                        .serialize(row)
                        .map_err(|source| BamcensusError::Csv {
                            context: format!("cannot write row to {path}"),
                            source,
                        })?;
                }
                println!("wrote {} matching GEOIDs to {}", rows.len(), path);
            }
            None => {
                let mut writer = csv::WriterBuilder::new().from_writer(std::io::stdout());
                for row in &rows {
                    writer
                        .serialize(row)
                        .map_err(|source| BamcensusError::Csv {
                            context: "cannot write row to stdout".to_string(),
                            source,
                        })?;
                }
                writer.flush().map_err(|source| BamcensusError::Io {
                    context: "cannot flush stdout".to_string(),
                    source,
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_max_concurrency_and_max_retries_flags() {
        let default_cli = TigerAppCli::try_parse_from([
            "tiger-app",
            "--polygon",
            "POLYGON((0 0, 1 0, 1 1, 0 1, 0 0))",
            "-o",
            "block",
            "--year",
            "2020",
        ])
        .unwrap();
        assert_eq!(default_cli.max_concurrency, None);
        assert_eq!(default_cli.max_retries, None);

        let serial_cli = TigerAppCli::try_parse_from([
            "tiger-app",
            "--polygon",
            "POLYGON((0 0, 1 0, 1 1, 0 1, 0 0))",
            "-o",
            "block",
            "--year",
            "2020",
            "--max-concurrency",
            "1",
            "--max-retries",
            "0",
        ])
        .unwrap();
        assert_eq!(serial_cli.max_concurrency, std::num::NonZeroUsize::new(1));
        assert_eq!(serial_cli.max_retries, Some(0));

        assert!(TigerAppCli::try_parse_from([
            "tiger-app",
            "--polygon",
            "POLYGON((0 0, 1 0, 1 1, 0 1, 0 0))",
            "-o",
            "block",
            "--year",
            "2020",
            "--max-concurrency",
            "0",
        ])
        .is_err());
    }
}
