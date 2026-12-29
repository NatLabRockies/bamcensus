# Python: ACS Data & Variable Discovery

`bamcensus` returns ACS + TIGER/Line results as a `geopandas.GeoDataFrame` in `EPSG:4326`.

## Downloading ACS Data (`run_acs_tiger`)

Make sure `CENSUS_API_TOKEN` is exported in your environment (or pass `acs_token="..."`).

```python
import bamcensus

gdf = bamcensus.run_acs_tiger(
    year=2020,
    geoids=["08059", "08091"],  # string "08059,08091" or iterable of strings
    output_resolution="census_tract",  # alias: wildcard="census_tract"
    acs_query=["NAME", "B01001_001E", "B19013_001E"],  # or "NAME,B01001_001E"
    acs_type="five_year",  # or "one_year"
    keep_tiger_fields=True,  # optional: retain all TIGER/Line DBF attributes
)

print(gdf.head())
```

### Key Arguments for `run_acs_tiger`

| Argument | Description |
| :--- | :--- |
| `year` | ACS and TIGER/Line vintage year (`int`). |
| `geoids` | Comma-separated string or iterable of GEOIDs (mutually exclusive with `polygon`). |
| `polygon` | Study area polygon (see [Polygon Inputs](spatial-and-plotting.md); requires `output_resolution`). |
| `spatial_predicate` | `"intersects"` *(default)*, `"centroid_within"`, `"within"`, or `"area_overlap[:fraction]"`. |
| `min_overlap` | Overlap fraction in `(0, 1]` for `"area_overlap"`. |
| `output_resolution` / `wildcard` | Target `GeoIdentifierType` (`"state"`, `"county"`, `"county_subdivision"`, `"place"`, `"census_tract"`, `"block_group"`, `"urban_area"`, `"cbsa"`, `"csa"`, `"zcta"`). |
| `acs_query` / `variables` | Variable names as a comma-separated string or iterable. |
| `acs_type` | `"five_year"` *(default)* or `"one_year"`. |
| `acs_token` / `acs_api_token` | Census API token (defaults to `CENSUS_API_TOKEN` env var). |
| `base_url` | Optional custom ACS API base URL (defaults to the Census API). |
| `keep_tiger_fields` | `True` to retain all TIGER DBF attributes (`False` by default). |
| `max_retries` | Maximum number of retries for transient HTTP/streaming failures (defaults to `3`). |

---

## Discovering & Validating ACS Variables

ACS variable codes vary across years and between 1-year and 5-year surveys. `bamcensus` provides two helpers backed by the Census Bureau's `variables.json` specification (cached locally after first fetch):

```python
# Search for median household income variables in 2022 5-year ACS
matches = bamcensus.search_acs_variables(
    year=2022,
    query="median household income",
    acs_type="five_year",
    limit=10,
)
for m in matches:
    print(m["name"], "—", m["label"])

# Validate variable names before running a large query (raises ValueError if invalid)
bamcensus.validate_acs_variables(
    year=2022,
    variables=["NAME", "B19013_001E"],
    acs_type="five_year",
)
```

### How `query` Works in `search_acs_variables`

`query` is a **plain-text, case-insensitive substring** (not a regular expression or multi-term boolean query) with leading/trailing whitespace trimmed. A variable matches if `query` appears anywhere in its:

- **`name`** — variable or table code (e.g., `"B19013"`, `"B01001_001E"`, `"DP03"`).
- **`label`** — hierarchical Census description (e.g., `"Median household income"`, `"Estimate!!Total:"`).
- **`concept`** — Census table title (e.g., `"SEX BY AGE"`, `"MEANS OF TRANSPORTATION TO WORK"`).

Passing `query=""` *(the default)* returns the first `limit` queryable variables without filtering. Each returned `dict` contains `name`, `label`, `concept`, `group`, and `predicate_type`.

The underlying catalog is loaded from the official Census Bureau `variables.json` endpoint (`https://api.census.gov/data/{year}/acs/{acs1|acs5}/variables.json`, documented in the [Census Data API User Guide](https://www.census.gov/data/developers/guidance/api-user-guide.html)) and cached locally after the first fetch. Both `search_acs_variables` and `validate_acs_variables` also accept `base_url`, `cache_policy` (`"use"`, `"refresh"`, or `"disabled"`), `cache_dir`, `max_age_secs`, and `max_retries`.
