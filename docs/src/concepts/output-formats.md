# Output Formats & TIGER Attributes

## CLI Output Formats (`--output-format`)

The CLI supports three output formats, inferred automatically from `--output-file` (`.csv`, `.geojson`/`.json`, `.shp`) or explicitly set via `--output-format`:

| Format | Flag Values | Layout | Geometry Representation |
| :--- | :--- | :--- | :--- |
| **CSV** *(default)* | `csv` | **Long format** (one row per `(geoid, variable)`) | WKT string in `geometry` column |
| **GeoJSON** | `geo-json`, `geojson` | **Wide format** (one Feature per `geoid`) | GeoJSON `Polygon` / `MultiPolygon` |
| **Shapefile** | `shapefile`, `shp` | **Wide format** (one feature per `geoid`) | `shapefile::Polygon` (2D rings) |

### Why Long CSV vs. Wide GIS?

- **CSV (Long format):** Each row has `(geoid, variable_name, value, geometry)` so adding more ACS variables or LODES segments does not change the CSV schema.
- **GeoJSON & Shapefile (Wide format):** Repeating large polygon geometries for every variable bloats file size. Wide format emits **one feature per GEOID** with each queried ACS variable or LODES segment as a property/attribute column.

### Shapefile Limitations to Keep in Mind

1. **10-character DBF field names:** Shapefile `.dbf` headers truncate field names to 10 characters. BAMCensus deterministically truncates and deduplicates colliding names.
2. **Homogeneous geometry type:** Shapefile writers cannot mix `Polygon` and `MultiPolygon` records in one file, so BAMCensus normalizes both into `shapefile::Polygon`.

---

## Python Output (`geopandas.GeoDataFrame`)

Python functions (`run_acs_tiger`, `run_wac_tiger`, `run_rac_tiger`, `run_od_tiger`) return a **`geopandas.GeoDataFrame`** in `EPSG:4326` (long format, one row per `(geoid, variable)` with `geometry` parsed via Shapely).

- For `run_od_tiger`, the returned geometry columns depend on `join`:
  - `join="destination"` *(default)*: `destination_geometry`
  - `join="origin"`: `origin_geometry`
  - `join="both"`: both `origin_geometry` and `destination_geometry` (with `destination_geometry` set as the active GeoDataFrame geometry)

---

## Retaining All TIGER/Line DBF Attributes (`--keep-tiger-fields`)

By default, BAMCensus extracts only the `GEOID` and polygon geometry from TIGER/Line `.dbf` files to keep memory usage low on large block queries.

Pass `--keep-tiger-fields` (CLI), `keep_tiger_fields=True` (Python), or set `keep_tiger_fields: true` (Rust) to retain **all** TIGER/Line DBF attributes (such as `NAME`, `ALAND`, `AWATER`, `MTFCC`, `FUNCSTAT`, `INTPTLAT`, `INTPTLON`).

- **Collision handling:** If a TIGER attribute name collides with an existing output column (for example, `GEOID` or `NAME` in an ACS query), the TIGER attribute is automatically prefixed with `tiger_` (e.g., `tiger_NAME`, `tiger_GEOID`).
