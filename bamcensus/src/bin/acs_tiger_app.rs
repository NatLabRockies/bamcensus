use bamcensus::app::acs_tiger_args::AcsTigerAppCli;
use bamcensus::error::report_cli_result;
use clap::Parser;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    env_logger::init();
    let args = AcsTigerAppCli::parse();
    report_cli_result(args.run().await)
}
