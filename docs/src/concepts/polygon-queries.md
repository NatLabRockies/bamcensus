# Polygon Queries & Spatial Predicates

Instead of looking up FIPS/GEOID codes ahead of time, you can pass a **polygon** directly to ACS, LODES, or standalone TIGER queries.

## How Polygon Resolution Works

1. BAMCensus determines which states intersect your polygon using TIGER/Line state boundaries.
2. It downloads and caches the TIGER/Line shapefile(s) at your requested `--output-resolution` for those states.
3. It evaluates your chosen **spatial predicate** against each candidate Census geography.
4. Matching GEOIDs are passed into the ACS or LODES query pipeline (or returned directly by `bamcensus tiger` / `resolve_geoids`).

> **Whole-geography selection:** Polygon queries select **whole** output geographies; geometries and data values are **not** clipped or area-weighted to the polygon boundary. A polygon with no matching geographies returns an empty result without requesting ACS or LODES data.

---

## Supported Spatial Predicates

| Predicate | CLI (`--spatial-predicate`) | Python (`spatial_predicate`) | Behavior |
| :--- | :--- | :--- | :--- |
| **Intersects** *(default)* | `intersects` | `"intersects"` | Selects any geography whose boundary touches or overlaps the polygon. |
| **Centroid Within** | `centroid-within` | `"centroid_within"` | Selects geographies whose interior centroid falls inside the polygon. |
| **Within** | `within` | `"within"` | Selects geographies completely contained inside the polygon. |
| **Area Overlap** | `area-overlap` or `area-overlap:0.5` | `"area_overlap"` or `"area_overlap:0.5"` | Selects geographies where `(intersection_area / geography_area) >= threshold` (threshold in `(0, 1]`; also configurable via `--min-overlap` / `min_overlap`). |

---

## Accepted Polygon Inputs

- **CLI:** Inline WKT or GeoJSON string, or a path to a `.wkt`, `.geojson`, `.json`, or `.shp` file.
- **Python:** Inline WKT/GeoJSON string, file path (`str` / `os.PathLike`), `shapely` geometry (`BaseGeometry`), `geopandas.GeoDataFrame` or `GeoSeries`, or any GeoJSON-like `Mapping` / `__geo_interface__` object.
- **Rust:** `RegionFilter::new_geometry(Geometry<f64>, SpatialPredicate)`.

---

## CRS & Topology Requirements

- **CLI & Rust:** Coordinates must already be longitude/latitude in **EPSG:4269** (NAD83) or **EPSG:4326** (WGS84). Inputs must be topologically valid, and antimeridian-crossing polygons should be split at the antimeridian.
- **Python (`GeoDataFrame` / `GeoSeries`):** If a CRS is attached and is not EPSG:4326 or EPSG:4269, `bamcensus-py` automatically reprojects it to `EPSG:4326` before passing it to Rust.
- **Planar predicates:** Spatial predicates (including `area-overlap`) are evaluated in planar longitude/latitude coordinates rather than geodesic or equal-area projections.
