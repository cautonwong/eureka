//! Glue from the front door to `validate-rs` and manifest/project CLI commands.

use std::process::ExitCode;

use clap::ArgMatches;

pub fn run(_command: &str, _matches: &ArgMatches) -> ExitCode {
    crate::cli::west::run_cli_from_env()
}
