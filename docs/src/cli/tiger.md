# TIGER Spatial Lookup (`bamcensus tiger`)

Use `bamcensus tiger` to resolve a polygon directly to matching TIGER/Line GEOIDs—and optionally export geometries and TIGER DBF attributes—without running an ACS or LODES download.

---

## Examples

### Print matching GEOIDs to stdout (CSV)

```sh
bamcensus tiger \
  --polygon="POLYGON ((-104.99 39.74, -104.98 39.74, -104.98 39.75, -104.99 39.75, -104.99 39.74))" \
  --year=2020 \
  --output-resolution=census-tract
```

### Export matching polygons with all TIGER attributes to a Shapefile

```sh
bamcensus tiger \
  --polygon=study_area.geojson \
  --year=2020 \
  --output-resolution=census-tract \
  --spatial-predicate=centroid-within \
  --keep-tiger-fields \
  --output-file=tracts.shp
```

---

## Arguments Reference

| Flag | Required | Description |
| :--- | :--- | :--- |
| `--polygon` | Yes | Inline WKT/GeoJSON string or path to `.wkt`, `.geojson`, `.json`, or `.shp`. |
| `--output-resolution` (`-o`, alias `--aggregation`) | Yes | Target `GeoidType` (`state`, `county`, `county-subdivision`, `place`, `census-tract`, `block-group`, `block`). |
| `--year` | Yes | TIGER/Line vintage year. |
| `--spatial-predicate` | No | `intersects` *(default)*, `centroid-within`, `within`, or `area-overlap[:fraction]`. |
| `--min-overlap` | No | Overlap threshold in `(0, 1]` when `--spatial-predicate=area-overlap`. |
| `--include-geometry` | No | Include WKT `geometry` column in CSV output (always included for GeoJSON/Shapefile). |
| `--output-file` | No | Output path; prints CSV to stdout if omitted. |
| `--output-format` | No | `csv`, `geo-json` (`geojson`), or `shapefile` (`shp`). |
| `--keep-tiger-fields` | No | Retain all TIGER/Line DBF attributes. |
| `--max-concurrency` | No | Maximum concurrent TIGER/Line downloads (defaults to `8`). |
| `--max-retries` | No | Maximum retries for transient HTTP/streaming failures (defaults to `3`). |
