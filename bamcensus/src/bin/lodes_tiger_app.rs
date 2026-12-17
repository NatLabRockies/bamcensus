use bamcensus::app::lodes_tiger_args::LodesTigerCli;
use bamcensus_core::ops::cli::handle_app_result;
use clap::Parser;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    env_logger::init();
    let cli = LodesTigerCli::parse();
    handle_app_result(cli.run().await)
}
