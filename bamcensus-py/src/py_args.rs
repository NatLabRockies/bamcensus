use crate::error::{geo_identifier_err_to_py, spatial_err_to_py, tiger_err_to_py};
use bamcensus_core::model::cache::{CacheConfig, CachePolicy};
use bamcensus_core::model::identifier::{GeoIdentifier, GeoIdentifierType, GeoidType};
use bamcensus_core::model::spatial::{RegionFilter, SpatialPredicate};
use bamcensus_core::ops::cache::DiskCache;
use bamcensus_core::ops::http::RetryClient;
use bamcensus_tiger::model::{TigerAttributes, TigerFieldValue};
use bamcensus_tiger::ops::geometry_io::parse_geometry_input;
use itertools::Itertools;
use pyo3::types::{PyDict, PyNone};
use pyo3::{exceptions::PyValueError, prelude::*};
use serde::de;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::str::FromStr;

pub fn get_opt_string(key: &str, map: Option<&Bound<'_, PyDict>>) -> PyResult<Option<String>> {
    let Some(map) = map else {
        return Ok(None);
    };
    let item_opt = map
        .get_item(key)
        .map_err(|e| PyValueError::new_err(format!("failure retrieving key {key}: {e}")))?;
    let Some(item) = item_opt else {
        return Ok(None);
    };
    if item.is_none() {
        return Ok(None);
    }
    let string: String = item
        .extract()
        .map_err(|e| PyValueError::new_err(format!("value at {key} is not string. error: {e}")))?;
    Ok(Some(string))
}

pub fn get_opt_f64(key: &str, map: Option<&Bound<'_, PyDict>>) -> PyResult<Option<f64>> {
    let Some(map) = map else {
        return Ok(None);
    };
    let item_opt = map
        .get_item(key)
        .map_err(|e| PyValueError::new_err(format!("failure retrieving key {key}: {e}")))?;
    let Some(item) = item_opt else {
        return Ok(None);
    };
    if item.is_none() {
        return Ok(None);
    }
    if let Ok(value) = item.extract::<f64>() {
        return Ok(Some(value));
    }
    let string: String = item
        .extract()
        .map_err(|e| PyValueError::new_err(format!("value at {key} is not float. error: {e}")))?;
    string
        .trim()
        .parse::<f64>()
        .map(Some)
        .map_err(|e| PyValueError::new_err(format!("invalid float at {key}: {e}")))
}

pub fn get_opt_bool(key: &str, map: Option<&Bound<'_, PyDict>>) -> PyResult<Option<bool>> {
    let Some(map) = map else {
        return Ok(None);
    };
    let item_opt = map
        .get_item(key)
        .map_err(|e| PyValueError::new_err(format!("failure retrieving key {key}: {e}")))?;
    let Some(item) = item_opt else {
        return Ok(None);
    };
    if item.is_none() {
        return Ok(None);
    }
    let val: bool = item
        .extract()
        .map_err(|e| PyValueError::new_err(format!("value at {key} is not bool. error: {e}")))?;
    Ok(Some(val))
}

pub fn get_opt_u32(key: &str, map: Option<&Bound<'_, PyDict>>) -> PyResult<Option<u32>> {
    let Some(map) = map else {
        return Ok(None);
    };
    let item_opt = map
        .get_item(key)
        .map_err(|e| PyValueError::new_err(format!("failure retrieving key {key}: {e}")))?;
    let Some(item) = item_opt else {
        return Ok(None);
    };
    if item.is_none() {
        return Ok(None);
    }
    let val: u32 = item
        .extract()
        .map_err(|e| PyValueError::new_err(format!("value at {key} is not u32. error: {e}")))?;
    Ok(Some(val))
}

pub fn build_retry_client(max_retries: Option<u32>) -> RetryClient {
    RetryClient::builder()
        .with_optional_max_retries(max_retries)
        .build()
}

pub fn get_retry_client(map: Option<&Bound<'_, PyDict>>) -> PyResult<RetryClient> {
    let max_retries = get_opt_u32("max_retries", map)?;
    Ok(build_retry_client(max_retries))
}

pub fn parse_nonzero_usize(value: Option<usize>, name: &str) -> PyResult<Option<NonZeroUsize>> {
    match value {
        None => Ok(None),
        Some(0) => Err(PyValueError::new_err(format!("{name} must be >= 1"))),
        Some(n) => Ok(NonZeroUsize::new(n)),
    }
}

pub fn parse_cache_policy(raw: Option<&str>) -> PyResult<CachePolicy> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(CachePolicy::Use);
    };
    match val.to_ascii_lowercase().as_str() {
        "use" => Ok(CachePolicy::Use),
        "refresh" => Ok(CachePolicy::Refresh),
        "disabled" => Ok(CachePolicy::Disabled),
        _ => Err(PyValueError::new_err(format!(
            "unknown cache_policy '{val}'; expected 'use', 'refresh', or 'disabled'"
        ))),
    }
}

pub fn build_disk_cache(
    cache_policy: Option<&str>,
    cache_dir: Option<&str>,
    max_age_secs: Option<u64>,
) -> PyResult<DiskCache> {
    let policy = parse_cache_policy(cache_policy)?;
    let dir = cache_dir
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    Ok(DiskCache::new(CacheConfig {
        dir,
        policy,
        max_age_secs,
    }))
}

pub fn insert_tiger_attributes<'a>(
    py: Python<'a>,
    dict: &Bound<'a, PyDict>,
    attrs: &TigerAttributes,
) -> PyResult<()> {
    for (key, value) in attrs {
        let mut target_key = key.clone();
        if dict.contains(&target_key)? {
            let prefixed = format!("tiger_{key}");
            if !dict.contains(&prefixed)? {
                target_key = prefixed;
            } else {
                let mut suffix = 1usize;
                loop {
                    let candidate = format!("{prefixed}_{suffix}");
                    if !dict.contains(&candidate)? {
                        target_key = candidate;
                        break;
                    }
                    suffix += 1;
                }
            }
        }
        match value {
            TigerFieldValue::String(s) | TigerFieldValue::Date(s) => {
                dict.set_item(target_key, s)?;
            }
            TigerFieldValue::Integer(i) => dict.set_item(target_key, *i)?,
            TigerFieldValue::Float(f) => dict.set_item(target_key, *f)?,
            TigerFieldValue::Bool(b) => dict.set_item(target_key, *b)?,
            TigerFieldValue::Null => dict.set_item(target_key, PyNone::get(py))?,
        }
    }
    Ok(())
}

pub fn get_opt_string_deserializable<T>(
    key: &str,
    map: Option<&Bound<'_, PyDict>>,
) -> PyResult<Option<T>>
where
    T: de::DeserializeOwned,
{
    let Some(string) = get_opt_string(key, map)? else {
        return Ok(None);
    };
    let trimmed = string.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let t: T = serde_json::from_str(trimmed)
        .or_else(|_| serde_json::from_value(serde_json::Value::String(trimmed.to_string())))
        .map_err(|e| {
            PyValueError::new_err(format!(
                "failure decoding '{key}' argument from string '{string}': {e}"
            ))
        })?;
    Ok(Some(t))
}

pub fn get_raw_comma_separated(
    key: &str,
    map: Option<&Bound<'_, PyDict>>,
) -> PyResult<Option<Vec<String>>> {
    let Some(ss) = get_opt_string(key, map)? else {
        return Ok(None);
    };
    Ok(Some(
        ss.split(',')
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty())
            .collect_vec(),
    ))
}

pub fn get_comma_separated<T>(
    key: &str,
    map: Option<&Bound<'_, PyDict>>,
) -> PyResult<Option<Vec<T>>>
where
    T: de::DeserializeOwned,
{
    let Some(ss) = get_opt_string(key, map)? else {
        return Ok(None);
    };
    let result = ss
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|trimmed| {
            serde_json::from_str(trimmed)
                .or_else(|_| serde_json::from_value(serde_json::Value::String(trimmed.to_string())))
                .map_err(|e| format!("failure decoding comma-separated arguments in '{key}': {e}"))
        })
        .collect::<Result<Vec<T>, String>>();
    result.map(Some).map_err(|e| {
        PyValueError::new_err(format!(
            "failure decoding '{key}' argument as comma-separated list: {e}"
        ))
    })
}

pub fn get_output_resolution(
    map: Option<&Bound<'_, PyDict>>,
) -> PyResult<Option<GeoIdentifierType>> {
    if let Some(res) = get_opt_string_deserializable("wildcard", map)? {
        return Ok(Some(res));
    }
    get_opt_string_deserializable("output_resolution", map)
}

pub fn get_lodes_output_resolution(map: Option<&Bound<'_, PyDict>>) -> PyResult<Option<GeoidType>> {
    get_output_resolution(map)?
        .map(GeoidType::try_from)
        .transpose()
        .map_err(geo_identifier_err_to_py)
}

pub fn parse_spatial_predicate(
    predicate_str: Option<&str>,
    min_overlap: Option<f64>,
) -> Result<SpatialPredicate, String> {
    let raw = predicate_str.unwrap_or("intersects").trim();
    let is_bare_area_overlap = matches!(raw, "area_overlap" | "area-overlap");
    let is_prefixed_area_overlap =
        raw.starts_with("area_overlap:") || raw.starts_with("area-overlap:");

    if let Some(min_fraction) = min_overlap {
        if is_bare_area_overlap {
            let predicate = SpatialPredicate::AreaOverlap { min_fraction };
            predicate.validate().map_err(|e| e.to_string())?;
            return Ok(predicate);
        } else if is_prefixed_area_overlap {
            return Err(
                "specify overlap threshold via either spatial_predicate='area_overlap:<fraction>' or min_overlap=<fraction>, not both"
                    .to_string(),
            );
        } else {
            return Err(format!(
                "min_overlap can only be used with spatial_predicate='area_overlap' (found '{raw}')"
            ));
        }
    }

    if is_bare_area_overlap {
        return Err(
            "area_overlap predicate requires a threshold via spatial_predicate='area_overlap:<fraction>' or min_overlap=<fraction>"
                .to_string(),
        );
    }

    SpatialPredicate::from_str(raw).map_err(|e| e.to_string())
}

pub fn get_region_filter(map: Option<&Bound<'_, PyDict>>) -> PyResult<RegionFilter> {
    let geoids_opt = get_opt_string("geoids", map)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let polygon_opt = get_opt_string("polygon", map)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if geoids_opt.is_some() && polygon_opt.is_some() {
        return Err(PyValueError::new_err(
            "cannot specify both 'geoids' and 'polygon'",
        ));
    }

    if let Some(polygon_input) = polygon_opt {
        let predicate_str = get_opt_string("spatial_predicate", map)?;
        let min_overlap = get_opt_f64("min_overlap", map)?;
        let predicate = parse_spatial_predicate(predicate_str.as_deref(), min_overlap)
            .map_err(PyValueError::new_err)?;
        let geometry = parse_geometry_input(&polygon_input).map_err(tiger_err_to_py)?;
        return RegionFilter::new_geometry(geometry, predicate).map_err(spatial_err_to_py);
    }

    let output_resolution = get_output_resolution(map)?;
    let non_geoid_res = output_resolution.filter(|res| {
        matches!(
            res,
            GeoIdentifierType::UrbanArea
                | GeoIdentifierType::Cbsa
                | GeoIdentifierType::Csa
                | GeoIdentifierType::Zcta
        )
    });
    let geoids = match geoids_opt {
        None => vec![],
        Some(geoids_string) => geoids_string
            .split(',')
            .map(|s| {
                let s = s.trim();
                if !s.contains('=') {
                    if let Some(res) = non_geoid_res {
                        return res.identifier_from_str(s);
                    }
                }
                GeoIdentifier::try_from(s)
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(geo_identifier_err_to_py)?,
    };
    Ok(RegionFilter::GeoIdentifiers(geoids))
}
