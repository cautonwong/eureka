use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::config::{ConfigFile, Configuration};
use crate::cli::west::git;
use crate::cli::west::help;

const DEFAULT_MANIFEST_URL: &str = "https://github.com/zephyrproject-rtos/zephyr";
const DEFAULT_MANIFEST_FILE: &str = "west.yml";

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("init") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }

    let mut local = false;
    let mut manifest_url: Option<String> = None;
    let mut manifest_rev: Option<String> = None;
    let mut manifest_file: Option<String> = None;
    let mut clone_opts: Vec<String> = Vec::new();
    let mut directory: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-l" | "--local" => local = true,
            "-m" | "--manifest-url" => {
                i += 1;
                if i >= args.len() {
                    eprintln!(
                        "west init: error: argument -m/--manifest-url: expected one argument"
                    );
                    return ExitCode::from(2);
                }
                manifest_url = Some(args[i].clone());
            }
            s if s.starts_with("--manifest-url=") => {
                manifest_url = Some(s["--manifest-url=".len()..].to_string());
            }
            "--mr" | "--manifest-rev" => {
                i += 1;
                if i >= args.len() {
                    eprintln!(
                        "west init: error: argument --mr/--manifest-rev: expected one argument"
                    );
                    return ExitCode::from(2);
                }
                manifest_rev = Some(args[i].clone());
            }
            s if s.starts_with("--manifest-rev=") => {
                manifest_rev = Some(s["--manifest-rev=".len()..].to_string());
            }
            "--mf" | "--manifest-file" => {
                i += 1;
                if i >= args.len() {
                    eprintln!(
                        "west init: error: argument --mf/--manifest-file: expected one argument"
                    );
                    return ExitCode::from(2);
                }
                manifest_file = Some(args[i].clone());
            }
            s if s.starts_with("--manifest-file=") => {
                manifest_file = Some(s["--manifest-file=".len()..].to_string());
            }
            "-o" | "--clone-opt" => {
                i += 1;
                if i < args.len() {
                    clone_opts.push(args[i].clone());
                }
            }
            other if !other.starts_with('-') => {
                directory = Some(other.to_string());
            }
            other => {
                eprintln!("west init: error: unrecognized arguments: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    if local && (manifest_url.is_some() || manifest_rev.is_some()) {
        ctx.log.err(
            "-l/--local cannot be combined with -m/--manifest-url or --mr/--manifest-rev",
            true,
        );
        return ExitCode::from(1);
    }

    let mf_file = manifest_file.unwrap_or_else(|| DEFAULT_MANIFEST_FILE.to_string());
    let cwd = match env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            ctx.log
                .err(&format!("cannot get current directory: {e}"), true);
            return ExitCode::from(1);
        }
    };

    if local {
        let dir_arg = directory.unwrap_or_else(|| ".".to_string());
        let manifest_dir = if Path::new(&dir_arg).is_absolute() {
            PathBuf::from(&dir_arg)
        } else {
            cwd.join(&dir_arg)
        };
        let manifest_dir_canon = manifest_dir
            .canonicalize()
            .unwrap_or_else(|_| manifest_dir.clone());
        let Some(topdir) = manifest_dir_canon.parent().map(Path::to_path_buf) else {
            ctx.log.err(
                &format!("invalid local manifest directory: {dir_arg}"),
                true,
            );
            return ExitCode::from(1);
        };

        if let Some(existing) = find_existing_topdir(&topdir) {
            return already_initialized_error(ctx, &existing);
        }

        let mf_path = manifest_dir_canon.join(&mf_file);
        if !mf_path.is_file() {
            ctx.log.err(
                &format!("manifest file not found: {}", mf_path.display()),
                true,
            );
            return ExitCode::from(1);
        }

        let rel_name = manifest_dir_canon
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir_arg.clone());

        ctx.log
            .banner(&format!("Initializing with existing manifest {dir_arg}"));
        if let Err(e) = create_west_config(ctx, &topdir, &rel_name, &mf_file) {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
        ctx.log.banner(&format!(
            "Initialized. Now run \"west update\" inside {}.",
            topdir.display()
        ));
        return ExitCode::SUCCESS;
    }

    // Remote init (`west init [-m URL] [--mr REV] [directory]`)
    let topdir = match directory {
        Some(d) => {
            let p = PathBuf::from(&d);
            if p.is_absolute() { p } else { cwd.join(p) }
        }
        None => cwd.clone(),
    };
    if let Some(existing) = find_existing_topdir(&topdir) {
        return already_initialized_error(ctx, &existing);
    }

    let url = manifest_url.unwrap_or_else(|| DEFAULT_MANIFEST_URL.to_string());
    ctx.log
        .banner(&format!("Initializing in {}", topdir.display()));
    if let Err(e) = fs::create_dir_all(&topdir) {
        ctx.log
            .err(&format!("cannot create {}: {e}", topdir.display()), true);
        return ExitCode::from(1);
    }

    let temp_clone = topdir.join(".west-init-tmp");
    let _ = fs::remove_dir_all(&temp_clone);
    let mut clone_args: Vec<String> = vec!["clone".into()];
    if let Some(ref rev) = manifest_rev {
        clone_args.push("--branch".into());
        clone_args.push(rev.clone());
    }
    clone_args.extend(clone_opts);
    clone_args.push(url.clone());
    clone_args.push(temp_clone.to_string_lossy().into_owned());
    let arg_refs: Vec<&str> = clone_args.iter().map(String::as_str).collect();
    ctx.log.small_banner(&format!("Cloning {url}"));
    match git::run_git(&topdir, &arg_refs) {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let _ = fs::remove_dir_all(&temp_clone);
            ctx.log.err(
                &format!(
                    "failed to clone manifest repository {url}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                true,
            );
            return ExitCode::from(1);
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&temp_clone);
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    }

    let repo_name = extract_self_path(&temp_clone.join(&mf_file)).unwrap_or_else(|| {
        url.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("manifest")
            .trim_end_matches(".git")
            .to_string()
    });
    let final_dir = topdir.join(&repo_name);
    if let Some(parent) = final_dir.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::rename(&temp_clone, &final_dir) {
        let _ = fs::remove_dir_all(&temp_clone);
        ctx.log.err(
            &format!(
                "failed to move cloned manifest to {}: {e}",
                final_dir.display()
            ),
            true,
        );
        return ExitCode::from(1);
    }

    if let Err(e) = create_west_config(ctx, &topdir, &repo_name, &mf_file) {
        ctx.log.err(&e, true);
        return ExitCode::from(1);
    }
    ctx.log.banner(&format!(
        "Initialized. Now run \"west update\" inside {}.",
        topdir.display()
    ));
    ExitCode::SUCCESS
}

fn find_existing_topdir(start: &Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    loop {
        if cur.join(".west").is_dir() {
            return Some(cur);
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p.to_path_buf(),
            _ => return None,
        }
    }
}

fn already_initialized_error(ctx: &WestContext, existing: &Path) -> ExitCode {
    let west_path = existing.join(".west");
    ctx.log.err(
        &format!(
            "already initialized in {}, aborting.\n  Hint: if you do not want a workspace there, \n  remove this directory and re-run this command:\n\n  {}",
            existing.display(),
            west_path.display()
        ),
        true,
    );
    ExitCode::from(1)
}

fn create_west_config(
    ctx: &WestContext,
    topdir: &Path,
    manifest_path: &str,
    manifest_file: &str,
) -> Result<(), String> {
    let west_dir = topdir.join(".west");
    ctx.log.small_banner(&format!(
        "Creating {} and local configuration file",
        west_dir.display()
    ));
    fs::create_dir_all(&west_dir)
        .map_err(|e| format!("cannot create {}: {e}", west_dir.display()))?;
    let mut cfg = Configuration::load(Some(topdir))?;
    cfg.set("manifest.path", manifest_path, ConfigFile::Local)?;
    cfg.set("manifest.file", manifest_file, ConfigFile::Local)?;
    Ok(())
}

fn extract_self_path(manifest_file: &Path) -> Option<String> {
    let raw = fs::read_to_string(manifest_file).ok()?;
    let mut v = serde_json::Value::String(raw);
    let parsed = validate_rs::port::validate(&mut v).ok()?;
    parsed
        .get("manifest")?
        .get("self")?
        .get("path")?
        .as_str()
        .map(String::from)
}
