# LEHD / LODES + TIGER (`bamcensus lehd lodes`)

Query LEHD Origin-Destination Employment Statistics (LODES), aggregate block-level counts to your target resolution, and join with TIGER/Line geometries using `bamcensus lehd lodes` or `lodes_tiger_app`.

Three subcommands are available:
- `wac`: Workplace Area Characteristics
- `rac`: Residence Area Characteristics (LODES 8 only)
- `od`: Origin-Destination commuter flows (LODES 8 only)

---

## WAC & RAC Examples

```sh
# Workplace jobs (C000) aggregated to census tracts for Denver (08031)
bamcensus lehd lodes wac \
  --geoids=08031 \
  --year=2020 \
  --output-resolution=census-tract \
  --wac-segments=C000 \
  --fallback=try_2_years_back \
  --strict \
  --output-file=denver_wac.geojson
```

```sh
# Residence jobs (C000) within a polygon, exported as a Shapefile
bamcensus lehd lodes rac \
  --polygon=study_area.geojson \
  --spatial-predicate=centroid-within \
  --year=2021 \
  --output-resolution=block-group \
  --rac-segments=C000,CE01,CE02,CE03 \
  --output-file=study_rac.shp
```

### Common WAC / RAC Arguments

- `--geoids` / `--polygon`: Optional region filter. If omitted, queries all US states + DC.
- `--output-resolution` (`-o`): Target `GeoidType` (`state`, `county`, `county-subdivision`, `place`, `census-tract`, `block-group`, `block`). Defaults to `block`.
- `--year`: Dataset year *(required)*.
- `--wac-segments` / `--rac-segments`: Comma-separated segments (default: `C000`).
- `--edition`: `lodes6`, `lodes7`, or `lodes8` (default: `lodes8`; `rac` supports `lodes8` only).
- `--segment`: Workforce segment (`s000`, `sa01`–`sa03`, `se01`–`se03`, `si01`–`si03`; default: `s000`).
- `--jobtype`: Job type (`jt00`–`jt05`; default: `jt00`).
- `--fallback`: Fallback policy on 404 (`fail_always`, `try_N_years_back`, `try_N_years_forward`, `bidirectional_N_back_M_forward`; default: `fail_always`).
- `--strict`: Require SHA-256 checksum verification against `.csv.sha256sum` (fails on 404 or `lodes7`/earlier). Without `--strict`, checksums are verified when present and skipped on 404.
- `--output-file`, `--output-format`, `--keep-tiger-fields`: Same as `bamcensus acs download`.

---

## Origin-Destination (`od`) & `aux` Scoping

```sh
bamcensus lehd lodes od \
  --geoids=08031,08059 \
  --year=2020 \
  --output-resolution=census-tract \
  --od-segments=S000 \
  --part=main \
  --join=both \
  --output-file=denver_od.csv
```

### OD-Specific Arguments

| Flag | Values | Description |
| :--- | :--- | :--- |
| `--od-segments` | `S000`, `SA01`–`SA03`, `SE01`–`SE03`, `SI01`–`SI03` | Comma-separated OD job segments (default: `S000`). |
| `--part` | `main` *(default)*, `aux` | `main`: in-state home and work; `aux`: out-of-state home, in-state work. |
| `--join` | `destination` *(default)*, `origin`, `both` | Which endpoint(s) to filter by the region and join to TIGER geometries. |

> **Important `--part=aux` scoping behavior:**  
> LODES `aux` files are keyed by **workplace state**, and BAMCensus downloads OD files only for states overlapping `--geoids` or `--polygon` (or all states if no region is given). Therefore:
> - `--part=aux --join=origin` on a single-state region returns **0 rows** (every origin in that state's `aux` file is out-of-state).
> - `--part=aux --join=both` returns inbound cross-state flows *into* the queried state(s) and omits outbound flows to unqueried states.
> - To retrieve all outbound `aux` flows from a state, omit `--geoids`/`--polygon` or query the destination states explicitly.
