//! `hx build`: sync, run a target build command, write a build record.
//!
//! Not a west built-in; this is the hx Phase 0 build entry point
//! (dual-ecosystem registry RFC, EdgeC #647). Minimal and fail-closed:
//! by default it runs `hx sync` first (manifest pull + `hx.lock`) and
//! refuses to build if sync fails or any manifest project is not
//! synced. After the command runs it writes a build record (default
//! `<topdir>/hx-build-record.yaml`) with the command, every project's
//! resolved commit, artifact paths with sha256 hashes, and UTC
//! timestamps. A failed command or a missing artifact still produces
//! a record with `status: failed` and a non-zero exit code; a record
//! with `status: success` is only written when the command succeeded
//! and every declared artifact exists.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;
use crate::cli::west::manifest::{ImportFlag, Manifest};
use crate::cli::west::yaml_io;

use super::update_cmd;

struct BuildOpts {
    sync: bool,
    project: Option<String>,
    record: Option<PathBuf>,
    artifacts: Vec<String>,
    command: Vec<String>,
}

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    let opts = match parse_args(args) {
        Ok(Some(opts)) => opts,
        Ok(None) => {
            if let Some(h) = help::builtin_command_help("build") {
                print!("{h}");
            }
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            ctx.log.err(&format!("hx build: {e}"), true);
            return ExitCode::from(2);
        }
    };
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("build");
    };

    // Fail-closed: sync first; a failed sync never reaches the build.
    if opts.sync {
        let code = update_cmd::run_sync(ctx, &[]);
        if code != ExitCode::SUCCESS {
            ctx.log
                .err("hx build: sync failed; not building", true);
            return ExitCode::from(1);
        }
    }

    // Resolve every manifest project's commit before building; an
    // unsynced project means the source tree is not the pinned one.
    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(mf) => mf,
        Err(e) => {
            ctx.log.err(&format!("hx build: {e}"), true);
            return ExitCode::from(1);
        }
    };
    let mut projects = Vec::new();
    let mut build_dir = topdir.clone();
    let mut project_found = opts.project.is_none();
    for project in &mf.projects {
        if project.is_manifest_project {
            continue;
        }
        let commit = match project.sha("HEAD") {
            Ok(commit) => commit,
            Err(e) => {
                ctx.log.err(
                    &format!(
                        "hx build: project {} is not synced ({e}); run `hx sync` first",
                        project.name
                    ),
                    true,
                );
                return ExitCode::from(1);
            }
        };
        if opts.project.as_deref() == Some(project.name.as_str()) {
            project_found = true;
            if let Some(abspath) = &project.abspath {
                build_dir = abspath.clone();
            }
        }
        projects.push(serde_json::json!({
            "name": project.name,
            "path": project.path,
            "commit": commit,
        }));
    }
    if !project_found {
        ctx.log.err(
            &format!(
                "hx build: no manifest project named \"{}\"",
                opts.project.as_deref().unwrap_or_default()
            ),
            true,
        );
        return ExitCode::from(1);
    }

    ctx.log.banner(&format!(
        "hx build: {} (in {})",
        opts.command.join(" "),
        build_dir.display()
    ));
    let started_at = utc_now_iso8601();
    let start = Instant::now();
    let status = Command::new(&opts.command[0])
        .args(&opts.command[1..])
        .current_dir(&build_dir)
        .status();
    let duration_secs = start.elapsed().as_secs_f64();
    let finished_at = utc_now_iso8601();

    let (exit_code, mut failure) = match &status {
        Ok(s) => (s.code(), None),
        Err(e) => (
            None,
            Some(format!("cannot run \"{}\": {e}", opts.command[0])),
        ),
    };
    if failure.is_none() && exit_code != Some(0) {
        failure = Some(match exit_code {
            Some(code) => format!("build command exited with code {code}"),
            None => "build command terminated by signal".to_string(),
        });
    }

    // Artifacts are hashed only on a successful command; a missing
    // artifact turns the build into a failure (fail-closed).
    let mut artifacts = Vec::new();
    if failure.is_none() {
        for artifact in &opts.artifacts {
            let path = build_dir.join(artifact);
            match hash_artifact(&path) {
                Ok((sha256, size)) => artifacts.push(serde_json::json!({
                    "path": artifact,
                    "sha256": sha256,
                    "size": size,
                })),
                Err(e) => {
                    failure = Some(format!("artifact {artifact}: {e}"));
                    break;
                }
            }
        }
    }

    let record = serde_json::json!({
        "record-version": 1,
        "generated-by": "hx",
        "status": if failure.is_none() { "success" } else { "failed" },
        "command": opts.command,
        "cwd": relative_display(topdir, &build_dir),
        "started-at": started_at,
        "finished-at": finished_at,
        "duration-secs": (duration_secs * 1000.0).round() / 1000.0,
        "exit-code": exit_code,
        "failure": failure,
        "projects": projects,
        "artifacts": artifacts,
    });
    let record_path = opts
        .record
        .clone()
        .unwrap_or_else(|| topdir.join("hx-build-record.yaml"));
    if let Err(e) = fs::write(&record_path, yaml_io::dump_yaml(&record)) {
        ctx.log.err(
            &format!("hx build: cannot write {}: {e}", record_path.display()),
            true,
        );
        return ExitCode::from(1);
    }
    ctx.log
        .inf(&format!("=== wrote {}", record_path.display()), false);

    match &record["failure"] {
        serde_json::Value::Null => ExitCode::SUCCESS,
        serde_json::Value::String(f) => {
            ctx.log.err(&format!("hx build: {f}"), true);
            // Pass the build command's exit code through when it has one.
            match exit_code {
                Some(code) if (1..=255).contains(&code) => ExitCode::from(code as u8),
                _ => ExitCode::from(1),
            }
        }
        _ => ExitCode::from(1),
    }
}

fn parse_args(args: &[String]) -> Result<Option<BuildOpts>, String> {
    let mut opts = BuildOpts {
        sync: true,
        project: None,
        record: None,
        artifacts: Vec::new(),
        command: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(None),
            "--no-sync" => opts.sync = false,
            "--project" => {
                i += 1;
                opts.project = Some(
                    args.get(i)
                        .ok_or("--project requires a project name")?
                        .clone(),
                );
            }
            s if s.starts_with("--project=") => {
                opts.project = Some(s["--project=".len()..].to_string());
            }
            "--record" => {
                i += 1;
                opts.record = Some(PathBuf::from(
                    args.get(i).ok_or("--record requires a path")?,
                ));
            }
            s if s.starts_with("--record=") => {
                opts.record = Some(PathBuf::from(&s["--record=".len()..]));
            }
            "--artifact" => {
                i += 1;
                opts.artifacts.push(
                    args.get(i)
                        .ok_or("--artifact requires a path")?
                        .clone(),
                );
            }
            s if s.starts_with("--artifact=") => {
                opts.artifacts.push(s["--artifact=".len()..].to_string());
            }
            "--" => {
                opts.command = args[i + 1..].to_vec();
                break;
            }
            other => {
                return Err(format!(
                    "unrecognized argument \"{other}\"; put the build command after `--`"
                ));
            }
        }
        i += 1;
    }
    if opts.command.is_empty() {
        return Err("no build command given; usage: hx build [options] -- <command> [args...]"
            .to_string());
    }
    Ok(Some(opts))
}

fn hash_artifact(path: &Path) -> Result<(String, u64), String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !path.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    let digest = Sha256::digest(&bytes);
    Ok((format!("{digest:x}"), bytes.len() as u64))
}

fn relative_display(topdir: &Path, dir: &Path) -> String {
    match dir.strip_prefix(topdir) {
        Ok(rel) if rel.as_os_str().is_empty() => ".".to_string(),
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => dir.to_string_lossy().into_owned(),
    }
}

/// Current UTC time as `YYYY-MM-DDTHH:MM:SSZ` (no chrono dependency).
pub(crate) fn utc_now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let tod = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// Today's UTC date as `YYYY-MM-DD`.
pub(crate) fn utc_today() -> String {
    utc_now_iso8601()[..10].to_string()
}

/// Days since 1970-01-01 to (year, month, day); Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_from_days_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(civil_from_days(20_816), (2026, 12, 29));
    }

    #[test]
    fn parse_args_requires_command_after_dashes() {
        assert!(parse_args(&["make".into()]).is_err());
        assert!(parse_args(&["--".into()]).is_err());
        let opts = parse_args(&[
            "--no-sync".into(),
            "--artifact=out/app.bin".into(),
            "--".into(),
            "make".into(),
            "-j4".into(),
        ])
        .unwrap()
        .unwrap();
        assert!(!opts.sync);
        assert_eq!(opts.artifacts, ["out/app.bin"]);
        assert_eq!(opts.command, ["make", "-j4"]);
    }
}
