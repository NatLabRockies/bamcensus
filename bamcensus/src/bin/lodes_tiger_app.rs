use bamcensus::app::lodes_tiger_args::LodesTigerCli;
use bamcensus::error::report_cli_result;
use clap::Parser;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    env_logger::init();
    let cli = LodesTigerCli::parse();
    report_cli_result(cli.run().await)
}
