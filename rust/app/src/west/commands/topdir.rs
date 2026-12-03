use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("topdir") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("topdir");
    };
    // Verify via util-rs port that `.west` exists at topdir.
    let _ = util_rs::port::west_dir(Some(serde_json::Value::String(
        topdir.to_string_lossy().into_owned(),
    )));
    ctx.log
        .inf(&topdir.to_string_lossy().replace('\\', "/"), false);
    ExitCode::SUCCESS
}
