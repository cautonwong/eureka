use std::env;
use std::fs;
use std::path::{Path, PathBuf};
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
    let mut untracked = false;
    let mut active_only = false;
    let mut out_file: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--resolve" => {}
            "--freeze" => freeze = true,
            "--validate" => validate = true,
            "--path" => path = true,
            "--untracked" => untracked = true,
            "--active-only" => active_only = true,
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

    if untracked {
        let cwd = env::current_dir().unwrap_or_else(|_| topdir.clone());
        for u in untracked_paths(topdir, &mf) {
            let rel = u.strip_prefix(&cwd).unwrap_or(&u);
            ctx.log.inf(&rel.to_string_lossy(), false);
        }
        return ExitCode::SUCCESS;
    }

    let dict = match mf.as_dict(freeze, active_only) {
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

fn untracked_paths(topdir: &Path, mf: &Manifest) -> Vec<PathBuf> {
    let mut project_paths: Vec<PathBuf> = mf
        .projects
        .iter()
        .filter_map(|p| p.abspath.clone())
        .collect();
    project_paths.sort();

    let mut out = Vec::new();
    walk_untracked(topdir, &project_paths, &mut out);

    let west_dir = topdir.join(".west");
    out.retain(|p| p != &west_dir);
    out.sort();
    out
}

fn walk_untracked(dir: &Path, project_paths: &[PathBuf], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || path.is_symlink() {
            out.push(path);
            continue;
        }
        let mut recursed = false;
        for ppath in project_paths {
            if *ppath == path {
                recursed = true;
                break;
            }
            if ppath.starts_with(&path) {
                walk_untracked(&path, project_paths, out);
                recursed = true;
                break;
            }
        }
        if !recursed {
            out.push(path);
        }
    }
}
