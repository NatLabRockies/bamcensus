use crate::error::{bamcensus_err_to_py, lehd_err_to_py};
use crate::py_args::{
    get_comma_separated, get_lodes_output_resolution, get_opt_bool, get_opt_string,
    get_opt_string_deserializable, get_region_filter, get_retry_client, insert_tiger_attributes,
};
use bamcensus::app::lodes_tiger;
use bamcensus::model::od_join::OdJoin;
use bamcensus_core::model::identifier::HasGeoidString;
use bamcensus_lehd::model::{
    ChecksumPolicy, FallbackPolicy, LodesDataset, OdJobSegment, WacSegment,
};
use geozero::ToWkt;
use itertools::Itertools;
use pyo3::types::PyDict;
use pyo3::types::PyList;
use pyo3::{exceptions::PyRuntimeError, prelude::*};
use std::str::FromStr;

/// kwds example: https://pyo3.rs/main/function/signature#using-pyo3signature--
#[pyfunction]
#[pyo3(signature = (year, **kwds))]
pub fn run_wac_tiger_python<'a>(
    year: u64,
    kwds: Option<&Bound<'a, PyDict>>,
    py: Python<'a>,
) -> PyResult<pyo3::Bound<'a, PyList>> {
    let edition = get_opt_string_deserializable("edition", kwds)?.unwrap_or_default();
    let job_type = match get_opt_string_deserializable("job_type", kwds)? {
        Some(jt) => jt,
        None => get_opt_string_deserializable("jobtype", kwds)?.unwrap_or_default(),
    };
    let segment = get_opt_string_deserializable("segment", kwds)?.unwrap_or_default();
    let dataset = LodesDataset::WAC {
        edition,
        job_type,
        segment,
        year,
    };

    let region = get_region_filter(kwds)?;
    let wac_segments =
        get_comma_separated("wac_segments", kwds)?.unwrap_or_else(|| vec![WacSegment::default()]);
    let wildcard = get_lodes_output_resolution(kwds)?;
    let fallback_policy = match get_opt_string("fallback_policy", kwds)? {
        Some(policy_str) => FallbackPolicy::from_str(&policy_str).map_err(lehd_err_to_py)?,
        None => FallbackPolicy::FailAlways,
    };
    let keep_tiger_fields = get_opt_bool("keep_tiger_fields", kwds)?.unwrap_or(false);
    let strict = get_opt_bool("strict", kwds)?.unwrap_or(false);

    let client = get_retry_client(kwds)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;
    let result = py
        .detach(|| {
            runtime.block_on(lodes_tiger::run_region_with_checksum_policy(
                &client,
                &region,
                &wildcard,
                &wac_segments,
                &dataset,
                fallback_policy,
                keep_tiger_fields,
                ChecksumPolicy::from_strict(strict),
            ))
        })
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
            let dict = PyDict::new(py);
            let state = row.geoid.to_state().geoid_string();
            dict.set_item("source_year", result.selected_years.get(&state).copied())?;
            dict.set_item("geoid", row.geoid.geoid_string())?;
            dict.set_item("segment", row.value.segment.to_string())?;
            dict.set_item("value", row.value.value)?;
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

#[pyfunction]
#[pyo3(signature = (year, **kwds))]
pub fn run_rac_tiger_python<'a>(
    year: u64,
    kwds: Option<&Bound<'a, PyDict>>,
    py: Python<'a>,
) -> PyResult<pyo3::Bound<'a, PyList>> {
    let edition = get_opt_string_deserializable("edition", kwds)?.unwrap_or_default();
    let job_type = match get_opt_string_deserializable("job_type", kwds)? {
        Some(jt) => jt,
        None => get_opt_string_deserializable("jobtype", kwds)?.unwrap_or_default(),
    };
    let segment = get_opt_string_deserializable("segment", kwds)?.unwrap_or_default();
    let dataset = LodesDataset::RAC {
        edition,
        job_type,
        segment,
        year,
    };

    let region = get_region_filter(kwds)?;
    let rac_segments = match get_comma_separated("rac_segments", kwds)? {
        Some(segs) => segs,
        None => get_comma_separated("wac_segments", kwds)?
            .unwrap_or_else(|| vec![WacSegment::default()]),
    };
    let wildcard = get_lodes_output_resolution(kwds)?;
    let fallback_policy = match get_opt_string("fallback_policy", kwds)? {
        Some(policy_str) => FallbackPolicy::from_str(&policy_str).map_err(lehd_err_to_py)?,
        None => FallbackPolicy::FailAlways,
    };
    let keep_tiger_fields = get_opt_bool("keep_tiger_fields", kwds)?.unwrap_or(false);
    let strict = get_opt_bool("strict", kwds)?.unwrap_or(false);

    let client = get_retry_client(kwds)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;
    let result = py
        .detach(|| {
            runtime.block_on(lodes_tiger::run_region_with_checksum_policy(
                &client,
                &region,
                &wildcard,
                &rac_segments,
                &dataset,
                fallback_policy,
                keep_tiger_fields,
                ChecksumPolicy::from_strict(strict),
            ))
        })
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
            let dict = PyDict::new(py);
            let state = row.geoid.to_state().geoid_string();
            dict.set_item("source_year", result.selected_years.get(&state).copied())?;
            dict.set_item("geoid", row.geoid.geoid_string())?;
            dict.set_item("segment", row.value.segment.to_string())?;
            dict.set_item("value", row.value.value)?;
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

#[pyfunction]
#[pyo3(signature = (year, **kwds))]
pub fn run_od_tiger_python<'a>(
    year: u64,
    kwds: Option<&Bound<'a, PyDict>>,
    py: Python<'a>,
) -> PyResult<pyo3::Bound<'a, PyList>> {
    let edition = get_opt_string_deserializable("edition", kwds)?.unwrap_or_default();
    let job_type = match get_opt_string_deserializable("job_type", kwds)? {
        Some(jt) => jt,
        None => get_opt_string_deserializable("jobtype", kwds)?.unwrap_or_default(),
    };
    let od_part = match get_opt_string_deserializable("od_part", kwds)? {
        Some(part) => part,
        None => get_opt_string_deserializable("part", kwds)?
            .unwrap_or(bamcensus_lehd::model::OdPart::Main),
    };
    let dataset = LodesDataset::OD {
        edition,
        job_type,
        od_part,
        year,
    };

    let region = get_region_filter(kwds)?;
    let od_segments =
        get_comma_separated("od_segments", kwds)?.unwrap_or_else(|| vec![OdJobSegment::default()]);
    let od_join: OdJoin = get_opt_string_deserializable("join", kwds)?.unwrap_or_default();
    let wildcard = get_lodes_output_resolution(kwds)?;
    let fallback_policy = match get_opt_string("fallback_policy", kwds)? {
        Some(policy_str) => FallbackPolicy::from_str(&policy_str).map_err(lehd_err_to_py)?,
        None => FallbackPolicy::FailAlways,
    };
    let keep_tiger_fields = get_opt_bool("keep_tiger_fields", kwds)?.unwrap_or(false);
    let strict = get_opt_bool("strict", kwds)?.unwrap_or(false);

    let client = get_retry_client(kwds)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;
    let result = py
        .detach(|| {
            runtime.block_on(lodes_tiger::run_od_region_with_checksum_policy(
                &client,
                &region,
                &wildcard,
                &od_segments,
                &dataset,
                od_join,
                fallback_policy,
                keep_tiger_fields,
                ChecksumPolicy::from_strict(strict),
            ))
        })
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
            let dict = PyDict::new(py);
            let state = row.destination.to_state().geoid_string();
            dict.set_item("source_year", result.selected_years.get(&state).copied())?;
            dict.set_item("origin", row.origin.geoid_string())?;
            dict.set_item("destination", row.destination.geoid_string())?;
            dict.set_item("segment", row.value.segment.to_string())?;
            dict.set_item("value", row.value.value)?;
            if let Some(geom) = row.origin_geometry.as_ref() {
                let wkt = geom.to_wkt().map_err(|e| {
                    PyRuntimeError::new_err(format!("WKT serialization error: {e}"))
                })?;
                dict.set_item("origin_geometry", wkt)?;
            }
            if let Some(geom) = row.destination_geometry.as_ref() {
                let wkt = geom.to_wkt().map_err(|e| {
                    PyRuntimeError::new_err(format!("WKT serialization error: {e}"))
                })?;
                dict.set_item("destination_geometry", wkt)?;
            }
            if let Some(attrs) = row.origin_tiger_attributes.as_ref() {
                if od_join == OdJoin::Both {
                    let prefixed: bamcensus_tiger::model::TigerAttributes = attrs
                        .iter()
                        .map(|(k, v)| (format!("origin_{k}"), v.clone()))
                        .collect();
                    insert_tiger_attributes(py, &dict, &prefixed)?;
                } else {
                    insert_tiger_attributes(py, &dict, attrs)?;
                }
            }
            if let Some(attrs) = row.destination_tiger_attributes.as_ref() {
                if od_join == OdJoin::Both {
                    let prefixed: bamcensus_tiger::model::TigerAttributes = attrs
                        .iter()
                        .map(|(k, v)| (format!("destination_{k}"), v.clone()))
                        .collect();
                    insert_tiger_attributes(py, &dict, &prefixed)?;
                } else {
                    insert_tiger_attributes(py, &dict, attrs)?;
                }
            }
            Ok(dict)
        })
        .collect::<PyResult<Vec<_>>>()?;
    PyList::new(py, vals)
}
