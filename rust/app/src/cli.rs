#[path = "west/mod.rs"]
pub mod west;

use std::ffi::OsString;

use clap::{Arg, Command, value_parser};

/// The command `units::dispatch` gets when argv names no subcommand.
pub const ROOT: &str = "west";

fn rest() -> Arg {
    Arg::new("args")
        .num_args(0..)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
}

fn passthrough_subcommand(name: &'static str) -> Command {
    Command::new(name)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(rest())
}

/// Routes argv to a command in `units::dispatch`.
pub fn command() -> Command {
    Command::new(ROOT)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .args_conflicts_with_subcommands(true)
        .arg(rest())
        .subcommand(passthrough_subcommand("build"))
        .subcommand(passthrough_subcommand("cbb"))
        .subcommand(passthrough_subcommand("compare"))
        .subcommand(passthrough_subcommand("config"))
        .subcommand(passthrough_subcommand("diff"))
        .subcommand(passthrough_subcommand("forall"))
        .subcommand(passthrough_subcommand("grep"))
        .subcommand(passthrough_subcommand("list"))
        .subcommand(passthrough_subcommand("ls-mod"))
        .subcommand(passthrough_subcommand("manifest"))
        .subcommand(passthrough_subcommand("modules"))
        .subcommand(passthrough_subcommand("schema"))
        .subcommand(passthrough_subcommand("status"))
        .subcommand(passthrough_subcommand("sync"))
        .subcommand(passthrough_subcommand("topdir"))
        .subcommand(passthrough_subcommand("update"))
}
