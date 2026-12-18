# LODES Year Fallback Policies

The US Census LODES dataset has incomplete coverage across states and years. For example, Alaska data is missing for 2017–2021, and Michigan has gaps in 2022–2024.

When running multi-state or multi-year queries, BAMCensus provides a configurable **fallback policy** that automatically tries alternative years when a state/year download returns HTTP **404 Not Found**.

---

## Policy Options

| Policy | CLI / Python String | Rust Variant | Behavior |
| :--- | :--- | :--- | :--- |
| **Fail Always** *(CLI & Python default)* | `fail_always` | `FallbackPolicy::FailAlways` | Fails immediately on 404. |
| **Try Previous Years** *(Rust `Default` = 10)* | `try_N_years_back` | `FallbackPolicy::TryPreviousYears(n)` | Tries `year`, `year - 1`, ..., `year - n`. |
| **Try Next Years** | `try_N_years_forward` | `FallbackPolicy::TryNextYears(n)` | Tries `year`, `year + 1`, ..., `year + n`. |
| **Bidirectional** | `bidirectional_N_back_M_forward` | `FallbackPolicy::BiDirectional { past: n, future: m }` | Tries `year`, then `n` years back, then `m` years forward. |

### Example Candidate Order (`year = 2021`)

- `try_2_years_back`: `2021 → 2020 → 2019`
- `try_1_years_forward`: `2021 → 2022`
- `bidirectional_2_back_1_forward`: `2021 → 2020 → 2019 → 2022`

---

## How Fallback Affects TIGER & Metadata

- **TIGER vintage is unchanged:** Fallback only changes which LODES year is fetched. TIGER/Line geometries still use the vintage associated with the LODES edition (2020 for `lodes8`, 2010 for `lodes7`).
- **Non-404 errors are not retried by fallback:** HTTP 400/500 errors, checksum mismatches, and CSV parse errors fail immediately (transient network errors are handled separately by HTTP retries).
- **Tracking which year was actually used (`source_year` / `selected_years`):**
  - **CLI:** Writes a `<output>.metadata.json` sidecar file alongside the output file:
    ```json
    {
      "requested_year": 2020,
      "selected_years": {
        "02": 2016,
        "08": 2020
      }
    }
    ```
  - **Python:** Includes a `source_year` column on every returned row.
  - **Rust:** Populates `response.selected_years: BTreeMap<String, u64>` keyed by two-digit state FIPS.
