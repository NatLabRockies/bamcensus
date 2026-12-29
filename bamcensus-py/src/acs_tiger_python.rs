use crate::error::{bamcensus_err_to_py, classify_acs_err};
use crate::py_args::{
    build_disk_cache, build_retry_client, get_opt_bool, get_opt_string,
    get_opt_string_deserializable, get_output_resolution, get_raw_comma_separated,
    get_region_filter, get_retry_client, insert_tiger_attributes,
};
use bamcensus::app::acs_tiger::{self, AcsRegionQueryParams};
use bamcensus_acs::api::variables_api;
use bamcensus_acs::model::AcsType;
use bamcensus_core::model::identifier::HasGeoIdentifierString;
use geozero::ToWkt;
use itertools::Itertools;
use pyo3::types::PyDict;
use pyo3::types::PyList;
use pyo3::types::PyNone;
use pyo3::{
    exceptions::{PyRuntimeError, PyValueError},
    prelude::*,
};

#[pyfunction]
#[pyo3(signature = (year, **kwds))]
pub fn run_acs_tiger_python<'a>(
    year: u64,
    kwds: Option<&Bound<'a, PyDict>>,
    py: Python<'a>,
) -> PyResult<pyo3::Bound<'a, PyList>> {
    let acs_type = get_opt_string_deserializable("acs_type", kwds)?.unwrap_or(AcsType::FiveYear);
    // default: populations total
    let acs_get_query = if let Some(q) = get_raw_comma_separated("acs_query", kwds)? {
        q
    } else if let Some(q) = get_raw_comma_separated("variables", kwds)? {
        q
    } else {
        vec![String::from("B01001_001E")]
    };

    let region = get_region_filter(kwds)?;
    let output_resolution = get_output_resolution(kwds)?;
    let keep_tiger_fields = get_opt_bool("keep_tiger_fields", kwds)?.unwrap_or(false);
    let base_url = get_opt_string("base_url", kwds)?;
    let client = get_retry_client(kwds)?;
    let acs_api_token = match get_opt_string("acs_api_token", kwds)? {
        Some(t) => t,
        None => match get_opt_string("acs_token", kwds)? {
            Some(t) => t,
            None => std::env::var("CENSUS_API_TOKEN")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    PyValueError::new_err(
                        "missing ACS API token: pass acs_token=... or set CENSUS_API_TOKEN",
                    )
                })?,
        },
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;

    let params = AcsRegionQueryParams {
        base_url,
        year,
        acs_type,
        acs_get_query,
        region,
        output_resolution,
        acs_token: Some(acs_api_token),
        keep_tiger_fields,
    };

    let result = py
        .detach(|| runtime.block_on(acs_tiger::run_region_with_client(&client, &params)))
        .map_err(bamcensus_err_to_py)?;

    if !result.tiger_errors.is_empty() {
        let msg = result.tiger_errors.iter().join(",");
        return Err(PyRuntimeError::new_err(format!("tiger errors: {msg}")));
    }
    if !result.join_errors.is_empty() {
        let msg = result.join_errors.iter().join(",");
        return Err(PyRuntimeError::new_err(format!("join errors: {msg}")));
    }

    let vals = result
        .join_dataset
        .into_iter()
        .map(|row| {
            let dict: Bound<'_, PyDict> = PyDict::new(py);
            let value_json = row.acs_value.value;

            dict.set_item("geoid", row.geoid.geo_identifier_string())?;
            dict.set_item("name", row.acs_value.name)?;
            match value_json {
                serde_json::Value::Null => dict.set_item("value", PyNone::get(py)),
                serde_json::Value::Bool(b) => dict.set_item("value", b),
                serde_json::Value::Number(n) => match (n.as_f64(), n.as_i64()) {
                    (None, Some(i)) => dict.set_item("value", i),
                    (Some(f), None) => dict.set_item("value", f),
                    _ => Err(PyValueError::new_err(format!(
                        "cannot convert JSON Number to Python representation: {n}"
                    ))),
                },
                serde_json::Value::String(s) => dict.set_item("value", s),
                _ => dict.set_item("value", value_json.to_string()),
            }?;
            let wkt = row
                .geometry
                .to_wkt()
                .map_err(|e| PyRuntimeError::new_err(format!("WKT serialization error: {e}")))?;
            dict.set_item("geometry", wkt)?;
            if let Some(attrs) = row.tiger_attributes.as_ref() {
                insert_tiger_attributes(py, &dict, attrs)?;
            }
            Ok(dict)
        })
        .collect::<PyResult<Vec<_>>>()?;
    PyList::new(py, vals)
}

fn parse_acs_type(raw: Option<&str>) -> PyResult<AcsType> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(AcsType::FiveYear);
    };
    match val.to_ascii_lowercase().as_str() {
        "one_year" | "one-year" | "oneyear" | "acs1" | "1" => Ok(AcsType::OneYear),
        "five_year" | "five-year" | "fiveyear" | "acs5" | "5" => Ok(AcsType::FiveYear),
        _ => Err(PyValueError::new_err(format!(
            "unknown acs_type '{val}'; expected 'five_year'/'acs5' or 'one_year'/'acs1'"
        ))),
    }
}

fn acs_err_to_py(err: bamcensus_acs::AcsError) -> PyErr {
    let kind = classify_acs_err(&err);
    let msg = err.to_string();
    match kind {
        crate::error::PyErrorKind::Value => PyValueError::new_err(msg),
        crate::error::PyErrorKind::Io => pyo3::exceptions::PyIOError::new_err(msg),
        crate::error::PyErrorKind::Connection => pyo3::exceptions::PyConnectionError::new_err(msg),
        crate::error::PyErrorKind::Runtime => PyRuntimeError::new_err(msg),
    }
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (year, query="", acs_type=None, limit=25, base_url=None, cache_policy=None, cache_dir=None, max_age_secs=None, max_retries=None))]
pub fn search_acs_variables_python<'a>(
    year: u64,
    query: &str,
    acs_type: Option<&str>,
    limit: usize,
    base_url: Option<&str>,
    cache_policy: Option<&str>,
    cache_dir: Option<&str>,
    max_age_secs: Option<u64>,
    max_retries: Option<u32>,
    py: Python<'a>,
) -> PyResult<Bound<'a, PyList>> {
    let acs_type = parse_acs_type(acs_type)?;
    let cache = build_disk_cache(cache_policy, cache_dir, max_age_secs)?;
    let client = build_retry_client(max_retries);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;

    let registry = py
        .detach(|| {
            runtime.block_on(variables_api::load_or_fetch_variables_with_cache(
                &client, &cache, base_url, year, acs_type,
            ))
        })
        .map_err(acs_err_to_py)?;

    let hits = registry
        .search(query, limit)
        .into_iter()
        .map(|(name, meta)| {
            let dict = PyDict::new(py);
            dict.set_item("name", name)?;
            dict.set_item("label", &meta.label)?;
            dict.set_item("concept", meta.concept.as_deref())?;
            dict.set_item("group", meta.group.as_deref())?;
            dict.set_item("predicate_type", meta.predicate_type.as_deref())?;
            Ok(dict)
        })
        .collect::<PyResult<Vec<_>>>()?;

    PyList::new(py, hits)
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (year, variables, acs_type=None, base_url=None, cache_policy=None, cache_dir=None, max_age_secs=None, max_retries=None))]
pub fn validate_acs_variables_python(
    year: u64,
    variables: Vec<String>,
    acs_type: Option<&str>,
    base_url: Option<&str>,
    cache_policy: Option<&str>,
    cache_dir: Option<&str>,
    max_age_secs: Option<u64>,
    max_retries: Option<u32>,
    py: Python<'_>,
) -> PyResult<()> {
    let acs_type = parse_acs_type(acs_type)?;
    let cache = build_disk_cache(cache_policy, cache_dir, max_age_secs)?;
    let client = build_retry_client(max_retries);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;

    let registry = py
        .detach(|| {
            runtime.block_on(variables_api::load_or_fetch_variables_with_cache(
                &client, &cache, base_url, year, acs_type,
            ))
        })
        .map_err(acs_err_to_py)?;

    registry.validate(&variables).map_err(acs_err_to_py)
}
