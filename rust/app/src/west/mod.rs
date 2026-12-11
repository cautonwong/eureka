pub mod cmake_gen;
pub mod commands;
pub mod config;
pub mod extensions;
pub mod git;
pub mod help;
pub mod log;
pub mod manifest;
pub mod module_meta;
pub mod yaml_io;

use std::process::ExitCode;

pub fn run_cli_from_env() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    commands::run_cli(&argv)
}
