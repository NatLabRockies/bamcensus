# ACS + TIGER (`bamcensus acs`)

Use `bamcensus acs` (or the standalone `acs_tiger_app` binary) to search/validate ACS variables and download ACS estimates joined with TIGER/Line geometries.

Three subcommands are available:
- `download`: Query ACS data and join with TIGER/Line geometries *(requires `CENSUS_API_TOKEN` or `--acs-token`)*.
- `search`: Search cached or live Census `variables.json` by name, label, or concept *(no token required)*.
- `validate`: Validate ACS variable names against cached or live `variables.json` *(no token required)*.

---

## `download`: Quick Examples

### 1. Query by County GEOIDs (CSV output)

```sh
bamcensus acs download \
  --geoids=08031,08059 \
  --year=2020 \
  --acs-query=NAME,B01001_001E,B19013_001E \
  --acs-type=five-year \
  --output-resolution=census-tract \
  --output-file=denver_jeffco_acs.csv
```

### 2. Query by Polygon (GeoJSON output with TIGER attributes)

```sh
bamcensus acs download \
  --polygon="POLYGON ((-104.99 39.74, -104.98 39.74, -104.98 39.75, -104.99 39.75, -104.99 39.74))" \
  --spatial-predicate=intersects \
  --year=2020 \
  --acs-query=NAME,B01001_001E \
  --acs-type=five-year \
  --output-resolution=census-tract \
  --keep-tiger-fields \
  --output-file=study_area_acs.geojson
```

---

## `download` Arguments Reference

| Flag | Required | Description |
| :--- | :--- | :--- |
| `--geoids` *(alias `--geoid`)* | One of `--geoids` or `--polygon` | Comma-separated parent/target GEOIDs (e.g., `08031,08059`). |
| `--polygon` | One of `--geoids` or `--polygon` | Inline WKT/GeoJSON string or path to `.wkt`, `.geojson`, `.json`, or `.shp`. Requires `--output-resolution`. |
| `--spatial-predicate` | No | `intersects` *(default)*, `centroid-within`, `within`, or `area-overlap[:fraction]`. |
| `--min-overlap` | No | Overlap threshold in `(0, 1]` when `--spatial-predicate=area-overlap`. |
| `--output-resolution` *(alias `--aggregation`)* | Required for `--polygon` | Target `GeoIdentifierType`: `state`, `county`, `county-subdivision`, `place`, `census-tract`, `block-group`, `urban-area`, `cbsa`, `csa`, or `zcta`. *(ACS does not support `block`.)* |
| `--year` | Yes | ACS and TIGER/Line vintage year. |
| `--acs-query` | Yes | Comma-separated ACS variable names (e.g., `NAME,B01001_001E`). |
| `--acs-type` | Yes | `one-year` or `five-year`. |
| `--acs-token` (`-t`) | Unless `CENSUS_API_TOKEN` is set | Census API key. |
| `--output-file` | No | Output path. Defaults to `<year>-<acs_type>[-<resolution>].<ext>`. |
| `--output-format` | No | `csv`, `geo-json` (`geojson`), or `shapefile` (`shp`). Inferred from `--output-file` if omitted; defaults to `csv`. |
| `--keep-tiger-fields` | No | Retain all TIGER/Line DBF attributes (colliding names are prefixed with `tiger_`). |

---

## `search`: Discovering ACS Variables

Search cached or live Census `variables.json` without needing `CENSUS_API_TOKEN`:

```sh
bamcensus acs search \
  --year=2022 \
  --acs-type=five-year \
  --query="median household income" \
  --limit=10
```

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--year` | *(required)* | ACS vintage year. |
| `--acs-type` (`-a`) | `five-year` | `one-year` or `five-year`. |
| `--query` (`-q`) | `""` | Plain-text, case-insensitive substring matched against `name`, `label`, or `concept` (see [How `query` Works](../python/acs.md#how-query-works-in-search_acs_variables)). |
| `--limit` (`-l`) | `25` | Maximum number of matching variables to return. |
| `--json` | `false` | Emit matching variables as a JSON array (`name`, `label`, `concept`, `group`, `predicate_type`). |

---

## `validate`: Checking Variable Names

Validate comma-separated variable names against cached or live `variables.json` before running a large query (exits non-zero with suggestions on unknown variables):

```sh
bamcensus acs validate \
  --year=2022 \
  --acs-type=five-year \
  --variables=NAME,B19013_001E
```

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--year` | *(required)* | ACS vintage year. |
| `--acs-type` (`-a`) | `five-year` | `one-year` or `five-year`. |
| `--variables` (`-v`, alias `--acs-query`) | *(required)* | Comma-separated ACS variable names to validate. |

