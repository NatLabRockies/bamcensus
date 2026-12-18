# Overview for  Researchers

Mobility, land-use, energy, and urban systems research almost always needs **spatial Census data**: demographic counts, household income, housing stock, or employment locations attached to the geographic boundaries where people live and work.

In practice, getting from raw US Census portals to an analysis-ready spatial dataset is tedious and error-prone:

1. **Tabular data and geometry live in different places.** Demographic estimates (ACS) come from a REST API, employment data (LODES) come from per-state gzipped CSVs, and geographic boundaries (TIGER/Line) come from separate per-state or national shapefiles.
2. **Geographic resolutions don't always match.** LODES files are published only at the **Census Block** level, whereas researchers often want **Census Tracts**, **Block Groups**, or **Counties**—requiring careful GEOID truncation and summation.
3. **Vintages and coverage vary.** Block boundaries change every decennial census (2010 vs. 2020), and LODES has state-by-year coverage gaps.
4. **Joining and exporting takes boilerplate.** Parsing shapefiles, matching 11- to 15-digit FIPS/GEOID strings without dropping leading zeros, and exporting to CSV, GeoJSON, Shapefile, or `GeoDataFrame` adds repetitive glue code to every project.

**BAMCensus automates this entire pipeline.** Given a study region (by FIPS/GEOID codes or a polygon) and a target geographic resolution, it downloads the tabular Census data and matching TIGER/Line geometries concurrently, aggregates block-level data when needed, joins everything on zero-padded GEOIDs, and writes analysis-ready spatial outputs.

---

## The Three Census Data Pillars in BAMCensus

### 1. TIGER/Line Shapefiles (Geometries)

**TIGER/Line** (*Topologically Integrated Geographic Encoding and Referencing*) is the US Census Bureau's authoritative collection of geographic boundary files—states, counties, county subdivisions, places, census tracts, block groups, and census blocks.

- **What it gives you:** Polygon (and MultiPolygon) boundaries plus standard geographic identifiers (`GEOID`, `NAME`, `ALAND`, `AWATER`, etc.).
- **Why it matters:** Every tabular Census dataset uses a hierarchical **GEOID** (e.g., `080590098001` for a block group in Jefferson County, Colorado). BAMCensus downloads the right TIGER/Line vintage for your query, caches the `.zip` archives locally, and joins the boundaries to your tabular data.

### 2. American Community Survey (ACS)

The **American Community Survey (ACS)** is the Census Bureau's ongoing survey of US demographics, socioeconomics, housing, and commuting.

- **1-Year vs. 5-Year estimates:**
  - **ACS 5-Year (`five-year`)** pools 60 months of responses and covers **all** geographic levels down to **Block Groups** (though not individual Blocks). It is the standard choice for small-area analysis.
  - **ACS 1-Year (`one-year`)** reflects a single calendar year and is only published for geographies with populations of 65,000+ (typically states, large counties, and large places).
- **What it gives you:** Thousands of variables—such as total population (`B01001_001E`), median household income (`B19013_001E`), or commute mode share (`B08301_*`)—queried via the Census REST API (which requires a free `CENSUS_API_TOKEN`).

### 3. LEHD / LODES (Employment & Commuting Flows)

**LEHD** (*Longitudinal Employer-Household Dynamics*) publishes **LODES** (*LEHD Origin-Destination Employment Statistics*), which links workers' homes and workplaces at the **Census Block** level across most US states.

BAMCensus supports all three LODES table families:

- **WAC (Workplace Area Characteristics):** Jobs counted by **workplace** block, broken down by age, earnings, industry (NAICS), and worker demographics.
- **RAC (Residence Area Characteristics):** Jobs counted by **home** block using the same segment breakdowns.
- **OD (Origin-Destination):** Block-to-block **commuter flows** linking a home block (`h_geocode`) to a workplace block (`w_geocode`), split into `main` (in-state home and work) and `aux` (out-of-state home, in-state work).

Because LODES is always published at the block level, BAMCensus lets you specify a coarser `--output-resolution` (such as `census-tract` or `county`) and automatically aggregates the job counts before joining TIGER/Line geometries.

---

## Which Interface Should You Use?

| Interface | Best For | Output |
| :--- | :--- | :--- |
| **CLI** (`bamcensus`, `acs_tiger_app`, `lodes_tiger_app`) | Reproducible pipelines, shell scripts, and quick batch downloads | CSV (WKT), GeoJSON, Shapefile |
| **Python** (`bamcensus-py`) | Interactive notebooks, GeoPandas analysis, and map plotting | `geopandas.GeoDataFrame` (or `pandas.DataFrame`) |
| **Rust** (`bamcensus` crate) | High-throughput applications, custom pipelines, and direct `geo-types` integration | Typed Rust structs (`AcsTigerRow`, `LodesWacTigerRow`, `LodesOdTigerRow`) |
