use crate::error::tiger_err_to_py;
use crate::py_args::{insert_tiger_attributes, parse_spatial_predicate};
use bamcensus_core::model::identifier::{GeoidType, HasGeoidString};
use bamcensus_core::ops::http::RetryClient;
use bamcensus_tiger::model::TigerResourceBuilder;
use bamcensus_tiger::ops::geometry_io::parse_geometry_input;
use bamcensus_tiger::ops::spatial_resolver;
use geozero::ToWkt;
use pyo3::types::{PyDict, PyList};
use pyo3::{
    exceptions::{PyRuntimeError, PyValueError},
    prelude::*,
};

#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (year, polygon, output_resolution, spatial_predicate="intersects", min_overlap=None, include_geometry=false, keep_tiger_fields=false))]
pub fn resolve_geoids_python<'a>(
    year: u64,
    polygon: &str,
    output_resolution: &str,
    spatial_predicate: &str,
    min_overlap: Option<f64>,
    include_geometry: bool,
    keep_tiger_fields: bool,
    py: Python<'a>,
) -> PyResult<Bound<'a, PyList>> {
    let target_type: GeoidType = serde_json::from_str(output_resolution.trim())
        .or_else(|_| {
            serde_json::from_value(serde_json::Value::String(
                output_resolution.trim().to_string(),
            ))
        })
        .map_err(|e| {
            PyValueError::new_err(format!(
                "failure decoding 'output_resolution' argument from '{output_resolution}': {e}"
            ))
        })?;
    let predicate = parse_spatial_predicate(Some(spatial_predicate), min_overlap)
        .map_err(PyValueError::new_err)?;
    let geometry = parse_geometry_input(polygon).map_err(tiger_err_to_py)?;
    let builder = TigerResourceBuilder::new(year).map_err(tiger_err_to_py)?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            PyRuntimeError::new_err(format!("failure creating async rust tokio runtime: {e}"))
        })?;

    let client = RetryClient::default();
    let mut resolved = runtime
        .block_on(spatial_resolver::resolve_polygon_with_options(
            &client,
            &builder,
            &geometry,
            target_type,
            predicate,
            None,
            keep_tiger_fields,
        ))
        .map_err(tiger_err_to_py)?;

    if include_geometry || keep_tiger_fields {
        let rows = resolved
            .matched_geometries
            .into_iter()
            .map(|(geoid, geom)| {
                let dict = PyDict::new(py);
                dict.set_item("geoid", geoid.geoid_string())?;
                if include_geometry {
                    let wkt = geom.to_wkt().map_err(|e| {
                        PyRuntimeError::new_err(format!("WKT serialization error: {e}"))
                    })?;
                    dict.set_item("geometry", wkt)?;
                }
                if let Some(attrs) = resolved.matched_attributes.remove(&geoid) {
                    insert_tiger_attributes(py, &dict, &attrs)?;
                }
                Ok(dict)
            })
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(py, rows)
    } else {
        let geoids: Vec<String> = resolved
            .matched_geometries
            .into_iter()
            .map(|(geoid, _)| geoid.geoid_string())
            .collect();
        PyList::new(py, geoids)
    }
}
