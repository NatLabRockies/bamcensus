use bamcensus::app::acs_tiger_args::AcsTigerAppCli;
use bamcensus_core::ops::cli::handle_app_result;
use clap::Parser;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    env_logger::init();
    let args = AcsTigerAppCli::parse();
    handle_app_result(args.run().await)
}
