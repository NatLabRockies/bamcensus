use super::acs_tiger::{self, AcsRegionQueryParams};
use super::region_args::RegionCliArgs;
use crate::error::BamcensusError;
use crate::model::output::OutputFormat;
use crate::ops::output::write_acs_output;
use bamcensus_acs::api::variables_api;
use bamcensus_acs::model::AcsType;
use bamcensus_core::model::identifier::GeoidType;
use bamcensus_core::ops::http::RetryClient;
use clap::{Args, Parser, Subcommand};
use itertools::Itertools;
use serde::Serialize;
use std::path::Path;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
#[command(propagate_version = true)]
pub struct AcsTigerAppCli {
    #[command(subcommand)]
    pub command: AcsTigerSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum AcsTigerSubcommand {
    /// Download ACS data and join with TIGER/Line geometries
    Download(AcsDownloadArgs),
    /// Search cached or live Census ACS variables by name, label, or concept
    Search(AcsSearchArgs),
    /// Validate ACS variable names against cached or live Census variables.json
    Validate(AcsValidateArgs),
}

#[derive(Args, Debug)]
pub struct AcsDownloadArgs {
    #[command(flatten)]
    pub region: RegionCliArgs,
    /// produce output rows at the given geospatial resolution. original resolution if not specified.
    #[arg(short, long, alias = "aggregation")]
    pub output_resolution: Option<GeoidType>,
    /// year of ACS data / tiger lines data to retrieve
    #[arg(long)]
    pub year: u64,
    /// ACS data column to retrieve, see ACS documentation for columns by year/type
    #[arg(long)]
    pub acs_query: String,
    /// one or five year estimates, see ACS documentation for more information
    #[arg(short, long)]
    pub acs_type: AcsType,
    /// token for ACS API (can also be set via CENSUS_API_TOKEN)
    #[arg(short = 't', long, env = "CENSUS_API_TOKEN")]
    pub acs_token: String,
    /// path and file to write result. if not provided, will use a concatenation of the CLI arguments
    #[arg(long)]
    pub output_file: Option<String>,
    /// output file format (inferred from --output-file extension if omitted, defaulting to csv)
    #[arg(long, value_enum)]
    pub output_format: Option<OutputFormat>,
    /// retain all TIGER/Line DBF attributes on output rows
    #[arg(long, default_value_t = false)]
    pub keep_tiger_fields: bool,
}

#[derive(Args, Debug)]
pub struct AcsSearchArgs {
    /// ACS vintage year
    #[arg(long)]
    pub year: u64,
    /// one or five year estimates
    #[arg(short, long, default_value = "five-year")]
    pub acs_type: AcsType,
    /// case-insensitive substring matched against variable name, label, or concept
    #[arg(short, long, default_value = "")]
    pub query: String,
    /// maximum number of matching variables to return
    #[arg(short, long, default_value_t = 25)]
    pub limit: usize,
    /// output matching variables as JSON
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct AcsValidateArgs {
    /// ACS vintage year
    #[arg(long)]
    pub year: u64,
    /// one or five year estimates
    #[arg(short, long, default_value = "five-year")]
    pub acs_type: AcsType,
    /// comma-separated ACS variable names to validate
    #[arg(short, long, alias = "acs-query")]
    pub variables: String,
}

#[derive(Serialize)]
struct AcsSearchHit<'a> {
    name: &'a str,
    label: &'a str,
    concept: Option<&'a str>,
    group: Option<&'a str>,
    predicate_type: Option<&'a str>,
}

impl AcsTigerAppCli {
    pub async fn run(&self) -> Result<(), BamcensusError> {
        match &self.command {
            AcsTigerSubcommand::Download(args) => args.run().await,
            AcsTigerSubcommand::Search(args) => args.run().await,
            AcsTigerSubcommand::Validate(args) => args.run().await,
        }
    }
}

impl AcsDownloadArgs {
    pub async fn run(&self) -> Result<(), BamcensusError> {
        let acs_get_query = self.acs_query.split(',').map(String::from).collect_vec();
        let region = self
            .region
            .to_region_filter(self.output_resolution, false)?;
        let params = AcsRegionQueryParams {
            base_url: None,
            year: self.year,
            acs_type: self.acs_type,
            acs_get_query,
            region,
            output_resolution: self.output_resolution,
            acs_token: Some(self.acs_token.clone()),
            keep_tiger_fields: self.keep_tiger_fields,
        };

        let format = OutputFormat::resolve(self.output_format, self.output_file.as_deref());
        let res_msg = match self.output_resolution {
            Some(res) => res.to_string(),
            None => String::new(),
        };
        let filename = match &self.output_file {
            None => {
                let ext = format.extension();
                if res_msg.is_empty() {
                    format!("{}-{}.{ext}", self.year, self.acs_type)
                } else {
                    format!("{}-{}-{}.{ext}", self.year, self.acs_type, res_msg)
                }
            }
            Some(f) => f.clone(),
        };
        let res = acs_tiger::run_region(&params).await?;
        let total_errors = res.tiger_errors.len() + res.join_errors.len();
        println!(
            "found {} responses, {} errors",
            res.join_dataset.len(),
            total_errors
        );
        if !res.tiger_errors.is_empty() {
            println!("TIGER ERRORS");
            for row in res.tiger_errors.into_iter() {
                println!("{row}")
            }
        }

        if !res.join_errors.is_empty() {
            println!("JOIN ERRORS");
            for row in res.join_errors.into_iter() {
                println!("{row}")
            }
        }

        write_acs_output(res.join_dataset, Path::new(&filename), format)?;
        Ok(())
    }
}

impl AcsSearchArgs {
    pub async fn run(&self) -> Result<(), BamcensusError> {
        let client = RetryClient::default();
        let registry =
            variables_api::load_or_fetch_variables(&client, None, self.year, self.acs_type).await?;
        let hits = registry.search(&self.query, self.limit);
        if self.json {
            let payload: Vec<AcsSearchHit<'_>> = hits
                .into_iter()
                .map(|(name, meta)| AcsSearchHit {
                    name,
                    label: &meta.label,
                    concept: meta.concept.as_deref(),
                    group: meta.group.as_deref(),
                    predicate_type: meta.predicate_type.as_deref(),
                })
                .collect();
            let serialized = serde_json::to_string_pretty(&payload).map_err(|source| {
                BamcensusError::Json {
                    context: String::from("failure serializing ACS variable search results"),
                    source,
                }
            })?;
            println!("{serialized}");
            return Ok(());
        }

        if hits.is_empty() {
            println!(
                "no ACS variables matched {:?} for {} {}",
                self.query, self.year, self.acs_type
            );
            return Ok(());
        }

        for (name, meta) in hits {
            match meta.concept.as_deref() {
                Some(concept) if !concept.is_empty() => {
                    println!("{name}\t{}\t[{concept}]", meta.label);
                }
                _ => println!("{name}\t{}", meta.label),
            }
        }
        Ok(())
    }
}

impl AcsValidateArgs {
    pub async fn run(&self) -> Result<(), BamcensusError> {
        let variables: Vec<String> = self
            .variables
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(String::from)
            .collect();
        let client = RetryClient::default();
        let registry =
            variables_api::load_or_fetch_variables(&client, None, self.year, self.acs_type).await?;
        registry.validate(&variables)?;
        println!(
            "all {} variable(s) are valid for {} {}",
            variables.len(),
            self.year,
            self.acs_type
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_rejects_conflicting_geoids_and_polygon_and_missing_polygon_resolution() {
        assert!(AcsTigerAppCli::try_parse_from([
            "acs_tiger_app",
            "download",
            "--geoids=08031",
            "--polygon=POLYGON ((-105 39, -104 39, -104 40, -105 40, -105 39))",
            "--year=2020",
            "--acs-query=NAME",
            "--acs-type=five-year",
            "--acs-token=test-token",
        ])
        .is_err());

        let parsed = AcsTigerAppCli::try_parse_from([
            "acs_tiger_app",
            "download",
            "--polygon=POLYGON ((-105 39, -104 39, -104 40, -105 40, -105 39))",
            "--year=2020",
            "--acs-query=NAME",
            "--acs-type=five-year",
            "--acs-token=test-token",
        ])
        .unwrap();
        let AcsTigerSubcommand::Download(download) = parsed.command else {
            panic!("expected download subcommand");
        };
        assert_eq!(download.acs_token, "test-token");
        assert!(download
            .region
            .to_region_filter(download.output_resolution, false)
            .is_err());
    }

    #[test]
    fn cli_parses_search_and_validate_without_token() {
        let search = AcsTigerAppCli::try_parse_from([
            "acs_tiger_app",
            "search",
            "--year=2022",
            "--query=median household income",
            "--limit=10",
            "--json",
        ])
        .unwrap();
        let AcsTigerSubcommand::Search(search_args) = search.command else {
            panic!("expected search subcommand");
        };
        assert_eq!(search_args.year, 2022);
        assert_eq!(search_args.acs_type, AcsType::FiveYear);
        assert_eq!(search_args.query, "median household income");
        assert_eq!(search_args.limit, 10);
        assert!(search_args.json);

        let validate = AcsTigerAppCli::try_parse_from([
            "acs_tiger_app",
            "validate",
            "--year=2022",
            "--acs-type=one-year",
            "--variables=NAME,B19013_001E",
        ])
        .unwrap();
        let AcsTigerSubcommand::Validate(validate_args) = validate.command else {
            panic!("expected validate subcommand");
        };
        assert_eq!(validate_args.year, 2022);
        assert_eq!(validate_args.acs_type, AcsType::OneYear);
        assert_eq!(validate_args.variables, "NAME,B19013_001E");
    }
}
