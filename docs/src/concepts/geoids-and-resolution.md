# GEOIDs, Output Resolution & Wildcard Semantics

Every US Census geographic unit has a hierarchical **GEOID**—a zero-padded string built by concatenating parent FIPS/Census codes:

| `GeoidType` | CLI Value | Python Value | Digits | Example |
| :--- | :--- | :--- | :--- | :--- |
| `State` | `state` | `"state"` | 2 | `08` (Colorado) |
| `County` | `county` | `"county"` | 5 | `08059` (Jefferson County, CO) |
| `CountySubdivision` | `county-subdivision` | `"county_subdivision"` | 10 | `0805991645` |
| `Place` | `place` | `"place"` | 7 | `0820000` (Denver) |
| `CensusTract` | `census-tract` | `"census_tract"` | 11 | `08059009800` |
| `BlockGroup` | `block-group` | `"block_group"` | 12 | `080590098001` |
| `Block` | `block` | `"block"` | 15 | `080590098001001` |

ACS and TIGER workflows also support national (non-state-nested) `GeoIdentifierType` resolutions:

| `GeoIdentifierType` | CLI Value | Python Value | Digits | Example |
| :--- | :--- | :--- | :--- | :--- |
| `UrbanArea` | `urban-area` | `"urban_area"` | 5 | `urban_area=23527` (Denver--Aurora, CO) |
| `Cbsa` | `cbsa` | `"cbsa"` | 5 | `cbsa=19740` (Denver-Aurora-Centennial, CO) |
| `Csa` | `csa` | `"csa"` | 3 | `csa=216` (Denver-Aurora, CO) |
| `Zcta` | `zcta` | `"zcta"` | 5 | `zcta=80202` |

> **Important:** Always treat GEOIDs and geographic identifiers as **strings**, never integers, so leading zeros (such as `06` for California or `00001` for an Urban Area) are preserved. Because 5-digit `UrbanArea`, `Cbsa`, and `Zcta` codes share the same length as `County` GEOIDs, prefix them with `<type>=` (e.g., `urban_area=23527`) or pair bare codes with `--output-resolution` / `output_resolution`.

---

## Input Region vs. Output Resolution

Across the CLI, Python, and Rust interfaces, a query specifies two things:

1. **Input Region (`--geoids` or `--polygon`):**
   - One or more parent/target GEOIDs (e.g., `08` for Colorado, or `08031,08059` for Denver and Jefferson counties), **or**
   - A polygonal study area paired with a spatial predicate.
2. **Output Resolution (`--output-resolution` / `wildcard`):**
   - The target `GeoidType` granularity for the returned rows and TIGER/Line geometries.

### How Output Resolution Differs Between ACS and LODES

Even though the flag/parameter name is shared, the underlying execution differs because of how the Census Bureau publishes each dataset:

- **In ACS workflows:**
  Output resolution acts as a **server-side wildcard** (`for=<output_resolution>:*&in=...`) in the Census REST API query. The Census API returns estimates directly at the requested geography level.
  - *Constraint:* ACS does **not** publish data at the `block` level; the finest supported resolution is `block-group` (5-year ACS).

- **In LODES workflows:**
  Raw LODES files are **always** published per state at the **Census Block** level. When an output resolution (such as `census-tract` or `county`) is specified, BAMCensus:
  1. Downloads the state's block-level LODES `.csv.gz` file.
  2. Filters to blocks matching your input `geoids` or resolved `polygon`.
  3. **Truncates** each block GEOID to the target parent `GeoidType` and **sums** the job counts client-side.
  4. Joins the aggregated rows with TIGER/Line geometries at that target resolution.
  - *Default:* If `--output-resolution` is omitted in LODES, results are returned at the native `block` level.
