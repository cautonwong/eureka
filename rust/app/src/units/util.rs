//! Glue from the front door to `util-rs` and core CLI commands (`topdir`, `config`, `west`).

use std::process::ExitCode;

use clap::ArgMatches;

pub fn run(_command: &str, _matches: &ArgMatches) -> ExitCode {
    crate::cli::west::run_cli_from_env()
}
