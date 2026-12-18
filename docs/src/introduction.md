# BAMCensus User Guide

**BAMCensus** is a high-performance Rust toolkit—with a command-line interface, Python bindings (`bamcensus-py`), and Rust library crates—for downloading, aggregating, and spatially joining US Census datasets with TIGER/Line geometries.

## What this guide covers

- **[Overview for  Researchers](overview.md):** Why geometry-appended Census data matters and light introductions to TIGER/Line, ACS, and LEHD/LODES.
- **[Getting Started](getting-started/installation.md):** Installing the CLI, Python package, or Rust crates, setting `CENSUS_API_TOKEN`, and configuring the local TIGER cache.
- **[Core Concepts](concepts/geoids-and-resolution.md):** Census GEOID hierarchy, output resolution vs. wildcard semantics, polygon spatial predicates, output formats, and LODES fallback policies.
- **[CLI Guide](cli/acs.md):** Batch downloading CSV, GeoJSON, and Shapefile outputs from the terminal.
- **[Python Guide](python/acs.md):** Returning `geopandas.GeoDataFrame` objects directly in notebooks and analysis scripts.
- **[Rust Library Guide](rust/crates-and-workflows.md):** Embedding `bamcensus` workflows in Rust applications.
