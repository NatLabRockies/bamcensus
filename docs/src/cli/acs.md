# ACS + TIGER (`bamcensus acs`)

Query American Community Survey (ACS) variables and join them with TIGER/Line geometries using either `bamcensus acs` or the standalone `acs_tiger_app` binary.

> **Prerequisite:** Set `CENSUS_API_TOKEN` in your environment or pass `--acs-token`.

---

## Quick Examples

### 1. Query by County GEOIDs (CSV output)

```sh
bamcensus acs \
  --geoids=08031,08059 \
  --year=2020 \
  --acs-query=NAME,B01001_001E,B19013_001E \
  --acs-type=five-year \
  --output-resolution=census-tract \
  --output-file=denver_jeffco_acs.csv
```

### 2. Query by Polygon (GeoJSON output with TIGER attributes)

```sh
bamcensus acs \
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

## Arguments Reference

| Flag | Required | Description |
| :--- | :--- | :--- |
| `--geoids` *(alias `--geoid`)* | One of `--geoids` or `--polygon` | Comma-separated parent/target GEOIDs (e.g., `08031,08059`). |
| `--polygon` | One of `--geoids` or `--polygon` | Inline WKT/GeoJSON string or path to `.wkt`, `.geojson`, `.json`, or `.shp`. Requires `--output-resolution`. |
| `--spatial-predicate` | No | `intersects` *(default)*, `centroid-within`, `within`, or `area-overlap[:fraction]`. |
| `--min-overlap` | No | Overlap threshold in `(0, 1]` when `--spatial-predicate=area-overlap`. |
| `--output-resolution` *(alias `--aggregation`)* | Required for `--polygon` | Target `GeoidType`: `state`, `county`, `county-subdivision`, `place`, `census-tract`, or `block-group`. *(ACS does not support `block`.)* |
| `--year` | Yes | ACS and TIGER/Line vintage year. |
| `--acs-query` | Yes | Comma-separated ACS variable names (e.g., `NAME,B01001_001E`). |
| `--acs-type` | Yes | `one-year` or `five-year`. |
| `--acs-token` (`-t`) | Unless `CENSUS_API_TOKEN` is set | Census API key. |
| `--output-file` | No | Output path. Defaults to `<year>-<acs_type>[-<resolution>].<ext>`. |
| `--output-format` | No | `csv`, `geo-json` (`geojson`), or `shapefile` (`shp`). Inferred from `--output-file` if omitted; defaults to `csv`. |
| `--keep-tiger-fields` | No | Retain all TIGER/Line DBF attributes (colliding names are prefixed with `tiger_`). |
