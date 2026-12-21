# Rust Library Guide: Workspace Crates & Workflows

## Workspace Crates

| Crate | Responsibility |
| :--- | :--- |
| `bamcensus` | High-level orchestration (`app::acs_tiger`, `app::lodes_tiger`), output writers (`ops::output`), and CLI binaries. |
| `bamcensus-core` | Hierarchical `Geoid` / `GeoidType` models, state FIPS codes, `RegionFilter` / `SpatialPredicate`, and `RetryClient` HTTP retries. |
| `bamcensus-acs` | ACS 1-year and 5-year query builders, `variables.json` lookup/validation, and API client. |
| `bamcensus-lehd` | LODES WAC/RAC/OD models, fallback policies, checksum verification, and block-to-parent aggregators. |
| `bamcensus-tiger` | TIGER/Line URL resolution (2010–2020+ vintages), cached downloader, shapefile parser, and polygon spatial resolver. |
| `bamcensus-py` | PyO3/Maturin Python bindings. |

---

## Running ACS & LODES Polygon Workflows

Both `bamcensus::app::acs_tiger::run_region` and `bamcensus::app::lodes_tiger::run_region` (as well as `lodes_tiger::run_od_region` for OD flows) accept `RegionFilter::Geoids` or `RegionFilter::Geometry`:

```rust,no_run
use bamcensus::app::{acs_tiger, lodes_tiger};
use bamcensus::BamcensusError;
use bamcensus_acs::model::AcsType;
use bamcensus_core::model::identifier::GeoidType;
use bamcensus_core::model::spatial::{RegionFilter, SpatialPredicate};
use bamcensus_lehd::model::{FallbackPolicy, LodesDataset, WacSegment};
use geo::{polygon, Geometry};

async fn example() -> Result<(), BamcensusError> {
    let poly = polygon![
        (x: -104.99, y: 39.74), (x: -104.98, y: 39.74),
        (x: -104.98, y: 39.75), (x: -104.99, y: 39.75),
        (x: -104.99, y: 39.74),
    ];
    let region = RegionFilter::new_geometry(
        Geometry::Polygon(poly),
        SpatialPredicate::Intersects,
    )?;

    let acs = acs_tiger::run_region(&acs_tiger::AcsRegionQueryParams {
        base_url: None,
        year: 2021,
        acs_type: AcsType::FiveYear,
        acs_get_query: vec!["B01001_001E".into()],
        region: region.clone(),
        output_resolution: Some(GeoidType::CensusTract),
        acs_token: std::env::var("CENSUS_API_TOKEN").ok(),
        keep_tiger_fields: false,
    }).await?;

    let lodes = lodes_tiger::run_region(
        &region,
        &Some(GeoidType::CensusTract),
        &[WacSegment::C000],
        &LodesDataset::default().with_year(2021),
        FallbackPolicy::FailAlways,
    ).await?;

    println!("ACS rows: {}, LODES rows: {}", acs.join_dataset.len(), lodes.join_dataset.len());
    Ok(())
}
```

For LODES checksum enforcement, use `lodes_tiger::run_region_with_checksum_policy` or `lodes_tiger::run_od_region_with_checksum_policy` with `ChecksumPolicy::from_strict(true)`.

---

## Error Handling (`thiserror` Hierarchy)

Every crate exposes a strongly-typed `thiserror` error enum (`CoreError`, `GeoidError`, `SpatialError`, `AcsError`, `LehdError`, `TigerError`) that rolls up into `bamcensus::BamcensusError`. Fallible workflow functions return `Result<_, BamcensusError>`, allowing callers to match on specific domain failures or propagate with `?`.

---

## Customizing HTTP Retries (`RetryClient`)

The default `run`, `run_batch`, and `run_region` functions use `RetryClient::default()` (3 retries with exponential backoff). To customize or disable retries, construct a `RetryClient` and pass it to the `*_with_client` variants:

```rust,no_run
use bamcensus::app::acs_tiger::{self, AcsRegionQueryParams};
use bamcensus::BamcensusError;
use bamcensus_core::ops::http::RetryClient;
use std::time::Duration;

async fn example(params: &AcsRegionQueryParams) -> Result<(), BamcensusError> {
    let client = RetryClient::builder()
        .with_retry_bounds(Duration::from_millis(500), Duration::from_secs(30))
        .with_max_retries(5)
        .build();
    let response = acs_tiger::run_region_with_client(&client, params).await?;
    Ok(())
}
```

---

## Writing Outputs (`OutputFormat`)

Use `bamcensus::ops::output::{write_acs_output, write_lodes_output, write_lodes_od_output, write_tiger_output}` with `OutputFormat::Csv`, `OutputFormat::GeoJson`, or `OutputFormat::Shapefile` to write results directly to disk.
