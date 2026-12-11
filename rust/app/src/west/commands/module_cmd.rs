//! `hx modules` — module graph inspection and CMake generation.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::cli::west::cmake_gen;
use crate::cli::west::commands::WestContext;
use crate::cli::west::help;

const USAGE: &str = "usage: hx modules cmake --root <repo-root> --output <file> [--check]";

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        if let Some(doc) = help::builtin_command_help("modules") {
            print!("{doc}");
        }
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "cmake" => run_cmake(ctx, &args[1..]),
        other => {
            ctx.log.err(
                &format!("hx modules: unknown subcommand \"{other}\" (expected cmake)"),
                true,
            );
            ExitCode::from(2)
        }
    }
}

fn run_cmake(ctx: &WestContext, args: &[String]) -> ExitCode {
    let mut root = PathBuf::from(".");
    let mut output: Option<PathBuf> = None;
    let mut check = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                if i + 1 >= args.len() {
                    ctx.log
                        .err("hx modules cmake: --root requires a path", true);
                    return ExitCode::from(2);
                }
                i += 1;
                root = PathBuf::from(&args[i]);
            }
            s if s.starts_with("--root=") => {
                root = PathBuf::from(&s["--root=".len()..]);
            }
            "--output" | "-o" => {
                if i + 1 >= args.len() {
                    ctx.log
                        .err("hx modules cmake: --output requires a file path", true);
                    return ExitCode::from(2);
                }
                i += 1;
                output = Some(PathBuf::from(&args[i]));
            }
            s if s.starts_with("--output=") => {
                output = Some(PathBuf::from(&s["--output=".len()..]));
            }
            "--check" => check = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => {
                ctx.log.err(
                    &format!("hx modules cmake: unknown argument \"{other}\""),
                    true,
                );
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let Some(output) = output else {
        ctx.log
            .err("hx modules cmake: missing required `--output <file>`", true);
        return ExitCode::from(2);
    };

    let (generated, module_count) = match cmake_gen::generate(&root, &output) {
        Ok(v) => v,
        Err(e) => {
            ctx.log.err(&format!("hx modules cmake: {e}"), true);
            return ExitCode::from(1);
        }
    };

    if check {
        match std::fs::read(&output) {
            Ok(on_disk) if on_disk == generated.as_bytes() => {
                println!(
                    "modules cmake ok ({module_count} module(s), {} is up to date)",
                    output.display()
                );
                ExitCode::SUCCESS
            }
            Ok(_) => {
                ctx.log.err(
                    &format!(
                        "{} is stale; regenerate with `hx modules cmake --root {} --output {}`",
                        output.display(),
                        root.display(),
                        output.display()
                    ),
                    true,
                );
                ExitCode::from(1)
            }
            Err(e) => {
                ctx.log.err(
                    &format!(
                        "{}: {e}; generate it with `hx modules cmake --root {} --output {}`",
                        output.display(),
                        root.display(),
                        output.display()
                    ),
                    true,
                );
                ExitCode::from(1)
            }
        }
    } else {
        if let Some(parent) = output.parent()
            && !parent.as_os_str().is_empty()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            ctx.log.err(&format!("{}: {e}", parent.display()), true);
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(&output, generated) {
            ctx.log.err(&format!("{}: {e}", output.display()), true);
            return ExitCode::from(1);
        }
        println!(
            "modules cmake ok ({module_count} module(s) written to {})",
            output.display()
        );
        ExitCode::SUCCESS
    }
}
