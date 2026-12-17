use crate::error::bamcensus_err_to_py;
use crate::py_args::{
    get_opt_bool, get_opt_string, get_opt_string_deserializable, get_output_resolution,
    get_raw_comma_separated, get_region_filter, insert_tiger_attributes,
};
use bamcensus::app::acs_tiger::{self, AcsRegionQueryParams};
use bamcensus_acs::model::AcsType;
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
    } else if let Some(q) = get_raw_comma_separated("wac_segments", kwds)? {
        q
    } else {
        vec![String::from("B01001_001E")]
    };

    let region = get_region_filter(kwds)?;
    let output_resolution = get_output_resolution(kwds)?;
    let keep_tiger_fields = get_opt_bool("keep_tiger_fields", kwds)?.unwrap_or(false);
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
        base_url: None,
        year,
        acs_type,
        acs_get_query,
        region,
        output_resolution,
        acs_token: Some(acs_api_token),
        keep_tiger_fields,
    };

    let result = runtime
        .block_on(acs_tiger::run_region(&params))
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

            dict.set_item("geoid", row.geoid.to_string())?;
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
