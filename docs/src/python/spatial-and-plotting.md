# Python: Polygon Inputs, `resolve_geoids` & Plotting

## Accepted Polygon Inputs

Any Python function that accepts `polygon` (`run_acs_tiger`, `run_wac_tiger`, `run_rac_tiger`, `run_od_tiger`, `resolve_geoids`) handles:

- **Shapely geometries** (`Polygon`, `MultiPolygon`, `box(...)`)
- **`geopandas.GeoDataFrame` or `GeoSeries`** (automatically reprojected to `EPSG:4326` if needed and unioned)
- **GeoJSON-like `dict` / `__geo_interface__`** (`Polygon`, `Feature`, `FeatureCollection`)
- **WKT / GeoJSON string or file path** (`.wkt`, `.geojson`, `.json`, `.shp`)

```python
import bamcensus
from shapely.geometry import box

study_area = box(-104.99, 39.74, -104.98, 39.75)

gdf = bamcensus.run_wac_tiger(
    year=2021,
    polygon=study_area,
    spatial_predicate="intersects",  # or "centroid_within", "within", "area_overlap:0.5"
    output_resolution="census_tract",
    wac_segments="C000",
)
```

---

## Standalone GEOID Lookup (`resolve_geoids`)

Use `bamcensus.resolve_geoids` to map a polygon to matching TIGER/Line GEOIDs without downloading ACS or LODES data:

```python
# Returns list[str]
geoids = bamcensus.resolve_geoids(
    year=2020,
    polygon=study_area,
    output_resolution="census_tract",
    spatial_predicate="centroid_within",
)

# Returns pandas.DataFrame with TIGER attributes when keep_tiger_fields=True and include_geometry=False
tracts_df = bamcensus.resolve_geoids(
    year=2020,
    polygon=study_area,
    output_resolution="census_tract",
    keep_tiger_fields=True,
)

# Returns GeoDataFrame with TIGER attributes when include_geometry=True
tracts_gdf = bamcensus.resolve_geoids(
    year=2020,
    polygon=study_area,
    output_resolution="census_tract",
    include_geometry=True,
    keep_tiger_fields=True,
    max_concurrency=8,  # optional concurrent TIGER/Line downloads
    max_retries=3,      # optional transient HTTP retry limit
)
```

---

## Plotting `GeoDataFrame` Results

Because `bamcensus` returns standard `EPSG:4326` `GeoDataFrame` objects, you can plot them directly with `matplotlib` and `contextily` (see `examples/python_acs_example.ipynb` and `examples/python_lodes_example.ipynb`):

```python
import matplotlib.pyplot as plt
import contextily as ctx

# Filter to a single variable/segment before plotting choropleths
pop_gdf = gdf[gdf["name"] == "B01001_001E"].copy()
pop_gdf["value"] = pop_gdf["value"].astype(float)

ax = pop_gdf.to_crs(epsg=3857).plot(
    column="value",
    legend=True,
    alpha=0.7,
    edgecolor="black",
    linewidth=0.4,
    figsize=(8, 8),
)
ctx.add_basemap(ax, source=ctx.providers.CartoDB.Positron)
ax.set_axis_off()
plt.tight_layout()
plt.show()
```
