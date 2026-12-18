# Troubleshooting & FAQs

### Missing or Invalid `CENSUS_API_TOKEN`
**Symptom:** ACS queries fail immediately with an authentication or missing-token error.  
**Fix:** Request a free key at [api.census.gov/data/key_signup.html](https://api.census.gov/data/key_signup.html) and run `export CENSUS_API_TOKEN="your_key"`, or pass `--acs-token` (CLI) / `acs_token="..."` (Python).

### ACS Query Fails at `block` Resolution
**Symptom:** Requesting `--output-resolution=block` for ACS returns an unsupported query error.  
**Fix:** The Census Bureau does not publish ACS estimates at the block level. Use `block-group` (for `five-year` ACS) or `census-tract` / `county` / `state`.

### LODES Query Returns HTTP 404 for a State/Year
**Symptom:** A multi-state LODES query fails because one state is missing data for the requested year (e.g., Alaska 2017–2021).  
**Fix:** Pass `--fallback=try_4_years_back` (CLI) or `fallback_policy="try_4_years_back"` (Python). Check `<output>.metadata.json` (CLI) or the `source_year` column (Python) to see which year was used per state.

### Polygon Query Returns 0 Rows
**Symptom:** Passing `--polygon` or `polygon=...` returns an empty dataset without error.  
**Fix:**
1. Verify your coordinates are **longitude, latitude** (`x = lon`, `y = lat`) in `EPSG:4326` / `EPSG:4269` (not projected meters or swapped lat/lon).
2. If using `within` or `centroid-within` on a small polygon, try `intersects`.
3. In Python, ensure `GeoDataFrame` inputs have a valid `.crs` set so `bamcensus` can reproject them to `EPSG:4326`.

### TIGER/Line Downloads Are Slow or Failing
**Symptom:** Repeated runs re-download large state block shapefiles or hit transient timeouts.  
**Fix:**
- Ensure `~/.cache/bamcensus/tiger/` (or `$BAMCENSUS_CACHE_DIR/tiger/`) is writable and on a persistent filesystem.
- For `bamcensus tiger`, tune `--max-concurrency` (default `8`) and `--max-retries` (default `3`).
