# Installation & Configuration

## 1. CLI Binaries

Requires a Rust toolchain via [rustup](https://rustup.rs/). From the repository root:

```sh
cargo build -r
```

This builds the unified `bamcensus` binary as well as the standalone `acs_tiger_app` and `lodes_tiger_app` binaries under `target/release/`:

- `bamcensus acs ...` (equivalent to `acs_tiger_app ...`)
- `bamcensus lehd lodes ...` (equivalent to `lodes_tiger_app ...`)
- `bamcensus tiger ...` (standalone polygon-to-GEOID lookup)

---

## 2. Python (`bamcensus-py`)

Requires Python `>=3.10,<3.14` and a Rust toolchain. Inside your virtual or Conda environment, from the `bamcensus-py` directory:

```sh
pip install maturin geopandas pandas shapely
maturin develop --release
```

To also install plotting dependencies (`matplotlib`, `contextily`):

```sh
pip install ".[plot]"
```

Verify the installation:

```python
import bamcensus
print(bamcensus.__all__)
```

---

## 3. Rust Crates

Add `bamcensus` (and any needed sub-crates such as `bamcensus-core`, `bamcensus-acs`, `bamcensus-lehd`, or `bamcensus-tiger`) to your `Cargo.toml`:

```toml
[dependencies]
bamcensus = "0.4"
bamcensus-core = "0.4"
bamcensus-acs = "0.4"
bamcensus-lehd = "0.4"
tokio = { version = "1", features = ["full"] }
```

---

## 4. Census API Token (Required for ACS)

Queries to the US Census ACS REST API require a free API key. Request one at [api.census.gov/data/key_signup.html](https://api.census.gov/data/key_signup.html), then export it in your shell:

```sh
export CENSUS_API_TOKEN="your_census_api_key"
```

- **CLI:** Reads `CENSUS_API_TOKEN` automatically, or accepts `--acs-token <TOKEN>`.
- **Python:** Reads `CENSUS_API_TOKEN` automatically, or accepts `acs_token="..."` / `acs_api_token="..."`.
- **Rust:** Pass `Some(std::env::var("CENSUS_API_TOKEN")?)` or `None` (for public/unauthenticated endpoints if applicable).

LODES and TIGER/Line downloads do **not** require an API token.

---

## 5. TIGER/Line Local Cache

Downloaded TIGER/Line `.zip` shapefiles are cached locally so subsequent runs reuse previously downloaded geometry files without hitting Census servers again.

- **Default cache location:** `~/.cache/bamcensus/tiger/`
- **Custom location:** Set `BAMCENSUS_CACHE_DIR` to override the base cache directory (TIGER files are stored under `$BAMCENSUS_CACHE_DIR/tiger/`).

```sh
export BAMCENSUS_CACHE_DIR="/path/to/large/disk/bamcensus-cache"
```
