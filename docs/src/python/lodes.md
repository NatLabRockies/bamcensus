# Python: LODES Data (WAC, RAC, and OD)

`bamcensus` exposes three LODES functions that download block-level LODES files, aggregate to `output_resolution`, and join TIGER/Line geometries:

- `bamcensus.run_wac_tiger(year, **kwds)` — Workplace Area Characteristics
- `bamcensus.run_rac_tiger(year, **kwds)` — Residence Area Characteristics (LODES 8)
- `bamcensus.run_od_tiger(year, **kwds)` — Origin-Destination commuter flows (LODES 8)

All three return a `source_year` column indicating the actual LODES vintage downloaded for each row (useful when using `fallback_policy`).

---

## WAC & RAC Examples

```python
import bamcensus

# Workplace jobs (C000) aggregated to census tracts
wac_gdf = bamcensus.run_wac_tiger(
    year=2020,
    geoids="08059,08091",
    output_resolution="census_tract",
    wac_segments=["C000", "CE01", "CE02", "CE03"],
    fallback_policy="try_2_years_back",
    keep_tiger_fields=False,
)

# Residence jobs (C000) aggregated to block groups
rac_gdf = bamcensus.run_rac_tiger(
    year=2021,
    geoids="08031",
    output_resolution="block_group",
    rac_segments="C000",
)
```

### Common WAC / RAC Arguments

- `geoids` / `polygon`, `spatial_predicate`, `min_overlap`, `output_resolution` (or `wildcard`), `keep_tiger_fields`
- `wac_segments` / `rac_segments`: comma-separated string or iterable (default: `"C000"`)
- `edition`: `"lodes6"`, `"lodes7"`, or `"lodes8"` (`run_rac_tiger` supports `"lodes8"`)
- `segment`: workforce segment (`"s000"`, `"sa01"`–`"sa03"`, `"se01"`–`"se03"`, `"si01"`–`"si03"`)
- `job_type` / `jobtype`: `"jt00"`–`"jt05"`
- `fallback_policy`: `"fail_always"` *(default)*, `"try_N_years_back"`, `"try_N_years_forward"`, or `"bidirectional_N_back_M_forward"`
- `strict`: `True` to require SHA-256 checksum verification (`False` by default)
- `max_retries`: maximum number of retries for transient HTTP/streaming failures (defaults to `3`)

---

## Origin-Destination (`run_od_tiger`)

```python
od_gdf = bamcensus.run_od_tiger(
    year=2020,
    geoids="08031,08059",
    output_resolution="census_tract",
    od_segments="S000",
    od_part="main",     # (alias: part) "main" (in-state) or "aux" (out-of-state home, in-state work)
    join="both",        # "destination" (default), "origin", or "both"
)
```

- When `join="destination"`, returns a `GeoDataFrame` with `destination_geometry`.
- When `join="origin"`, returns a `GeoDataFrame` with `origin_geometry`.
- When `join="both"`, returns a `GeoDataFrame` with both `origin_geometry` and `destination_geometry` (with `destination_geometry` set as the active geometry column).
- When no rows match, returns an empty `pandas.DataFrame`.
- The same `od_part="aux"` workplace-state scoping rules described in the [CLI LODES guide](../cli/lodes.md#origin-destination-od--aux-scoping) apply here.
