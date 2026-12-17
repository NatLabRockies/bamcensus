use std::error::Error;
use std::process::ExitCode;

/// Prints an error and its `source()` chain to `stderr`, returning an appropriate [`ExitCode`].
pub fn handle_app_result<E: Error>(result: Result<(), E>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            let mut source = err.source();
            while let Some(cause) = source {
                eprintln!("  caused by: {cause}");
                source = cause.source();
            }
            ExitCode::FAILURE
        }
    }
}
