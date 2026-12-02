use std::fs;
use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;
use crate::cli::west::manifest::{self, ImportFlag, Manifest};
use crate::cli::west::yaml_io;

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("manifest") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("manifest");
    };

    let mut freeze = false;
    let mut validate = false;
    let mut path = false;
    let mut out_file: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--resolve" => {}
            "--freeze" => freeze = true,
            "--validate" => validate = true,
            "--path" => path = true,
            "-o" | "--out" => {
                if i + 1 >= args.len() {
                    eprintln!("west manifest: error: argument -o/--out: expected one argument");
                    return ExitCode::from(2);
                }
                i += 1;
                out_file = Some(args[i].clone());
            }
            s if s.starts_with("--out=") => {
                out_file = Some(s["--out=".len()..].to_string());
            }
            other => {
                eprintln!("west manifest: error: unrecognized arguments: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(e) => {
            ctx.log.dbg(&e);
            ctx.log.err(
                "can't run west manifest; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
    };

    if validate {
        return ExitCode::SUCCESS;
    }

    if path {
        match manifest::manifest_path(topdir, &ctx.config) {
            Ok(p) => {
                ctx.log.inf(&p.to_string_lossy(), false);
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                ctx.log.err(&e, true);
                return ExitCode::from(1);
            }
        }
    }

    let dict = match mf.as_dict(freeze) {
        Ok(d) => d,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };
    let dumped = yaml_io::dump_yaml(&dict);
    if let Some(out_path) = out_file {
        if let Err(e) = fs::write(&out_path, &dumped) {
            ctx.log
                .err(&format!("failed to write {out_path}: {e}"), true);
            return ExitCode::from(1);
        }
    } else {
        print!("{dumped}");
    }
    ExitCode::SUCCESS
}
