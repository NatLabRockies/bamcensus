# Reference: LODES Editions, Segments & Job Types

## LODES Editions

| Edition | CLI / Python | TIGER/Line Block Vintage | Supported Datasets |
| :--- | :--- | :--- | :--- |
| LODES 8 *(default)* | `lodes8` | 2020 Census Blocks | `wac`, `rac`, `od` |
| LODES 7 | `lodes7` | 2010 Census Blocks | `wac` |
| LODES 6 | `lodes6` | 2000 Census Blocks | `wac` |

---

## WAC & RAC Segments (`--wac-segments` / `--rac-segments`)

- `C000`: Total number of jobs *(default)*
- **Age:** `CA01` (≤ 29), `CA02` (30–54), `CA03` (≥ 55)
- **Earnings:** `CE01` (≤ $1,250/mo), `CE02` ($1,251–$3,333/mo), `CE03` (> $3,333/mo)
- **NAICS Industry Sectors:** `CNS01`–`CNS20`
- **Race / Ethnicity / Sex / Education / Firm Age & Size:** `CR01`–`CR07`, `CT01`–`CT02`, `CD01`–`CD04`, `CS01`–`CS02`, `CFA01`–`CFA05`, `CFS01`–`CFS05`

## OD Segments (`--od-segments`)

- `S000`: Total number of jobs *(default)*
- **Age:** `SA01` (≤ 29), `SA02` (30–54), `SA03` (≥ 55)
- **Earnings:** `SE01` (≤ $1,250/mo), `SE02` ($1,251–$3,333/mo), `SE03` (> $3,333/mo)
- **Industry Super-sectors:** `SI01` (Goods Producing), `SI02` (Trade, Transportation, Utilities), `SI03` (All Other Services)

---

## Job Types (`--jobtype` / `job_type`)

| Code | Description |
| :--- | :--- |
| `jt00` *(default)* | All Jobs |
| `jt01` | Primary Jobs |
| `jt02` | All Private Jobs |
| `jt03` | Private Primary Jobs |
| `jt04` | All Federal Jobs |
| `jt05` | Federal Primary Jobs |

## Workforce Segments (`--segment` for WAC/RAC)

- `s000` *(default)*: Total jobs
- `sa01`–`sa03`: Age groups
- `se01`–`se03`: Earnings groups
- `si01`–`si03`: Industry super-sectors
