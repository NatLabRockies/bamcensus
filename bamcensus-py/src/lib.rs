use pyo3::prelude::*;
mod acs_tiger_python;
mod error;
mod py_args;
mod tiger_python;
mod wac_tiger_python;

#[pymodule]
#[pyo3(name = "bamcensus_py")]
fn bamcensus_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(wac_tiger_python::run_wac_tiger_python, m)?)?;
    m.add_function(wrap_pyfunction!(wac_tiger_python::run_rac_tiger_python, m)?)?;
    m.add_function(wrap_pyfunction!(wac_tiger_python::run_od_tiger_python, m)?)?;
    m.add_function(wrap_pyfunction!(acs_tiger_python::run_acs_tiger_python, m)?)?;
    m.add_function(wrap_pyfunction!(
        acs_tiger_python::search_acs_variables_python,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        acs_tiger_python::validate_acs_variables_python,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(tiger_python::resolve_geoids_python, m)?)?;
    Ok(())
}
