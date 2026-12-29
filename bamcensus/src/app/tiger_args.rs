use super::region_args::RegionCliArgs;
use crate::error::BamcensusError;
use crate::model::output::OutputFormat;
use crate::ops::output::write_tiger_output;
use bamcensus_core::model::identifier::GeoIdentifierType;
use bamcensus_core::ops::http::RetryClient;
use bamcensus_tiger::model::TigerResourceBuilder;
use bamcensus_tiger::ops::geometry_io::parse_geometry_input;
use bamcensus_tiger::ops::spatial_resolver;
use clap::Parser;
use geo::{Geometry, GeometryCollection};
use std::path::Path;

#[derive(Parser, Debug)]
#[command(author, version, about = "Resolve a polygon to matching TIGER/Line GEOIDs", long_about = None)]
pub struct TigerAppCli {
    /// polygonal query region (inline WKT/GeoJSON, or path to .wkt, .geojson, .json, or .shp file)
    #[arg(long)]
    pub polygon: String,
    /// target geospatial resolution (state, county, county-subdivision, place, census-tract, block-group, block, urban-area, cbsa, csa, zcta)
    #[arg(short, long, alias = "aggregation")]
    pub output_resolution: GeoIdentifierType,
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
    /// optional file path to write results; prints CSV to stdout if omitted
    #[arg(long)]
    pub output_file: Option<String>,
    /// output file format (inferred from --output-file extension if omitted, defaulting to csv)
    #[arg(long, value_enum)]
    pub output_format: Option<OutputFormat>,
    /// retain all TIGER/Line DBF attributes on output rows
    #[arg(long, default_value_t = false)]
    pub keep_tiger_fields: bool,
    /// maximum number of concurrent TIGER/Line downloads (defaults to 8)
    #[arg(long)]
    pub max_concurrency: Option<std::num::NonZeroUsize>,
    /// maximum number of retries for transient HTTP and streaming failures (defaults to 3)
    #[arg(long)]
    pub max_retries: Option<u32>,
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
        let mut resolved = spatial_resolver::resolve_polygon_with_options(
            &client,
            &builder,
            &geometry,
            self.output_resolution,
            predicate,
            self.max_concurrency,
            self.keep_tiger_fields,
        )
        .await?;

        let format = OutputFormat::resolve(self.output_format, self.output_file.as_deref());
        let rows: Vec<_> = resolved
            .matched_geometries
            .into_iter()
            .map(|(geoid, geom)| {
                let attrs = resolved.matched_attributes.remove(&geoid);
                let out_geom = if self.include_geometry || format != OutputFormat::Csv {
                    geom
                } else {
                    Geometry::GeometryCollection(GeometryCollection(Vec::new()))
                };
                (geoid, out_geom, attrs)
            })
            .collect();

        let count = rows.len();
        write_tiger_output(rows, self.output_file.as_deref().map(Path::new), format)?;
        if let Some(path) = &self.output_file {
            println!("wrote {} matching GEOIDs to {}", count, path);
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
