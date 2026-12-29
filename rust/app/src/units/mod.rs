//! Written by `rust-anything app lift`: every command is answered in Rust.

use std::process::ExitCode;

use clap::ArgMatches;

mod util;
mod validate;

pub fn dispatch(command: &str, matches: &ArgMatches) -> Option<ExitCode> {
    match command {
        "topdir" | "config" | "west" | "schema" | "modules" => Some(util::run(command, matches)),
        "manifest" | "list" | "compare" | "diff" | "status" | "forall" | "grep" | "update" | "sync" | "build" | "cbb"
        | "ls-mod" => Some(validate::run(command, matches)),
        _ => None,
    }
}
