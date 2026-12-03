use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;
use crate::cli::west::log::Verbosity;
use crate::cli::west::manifest::{ImportFlag, Manifest, Project};

fn name_and_path(p: &Project) -> String {
    format!("{} ({})", p.name, p.path)
}

fn load_manifest(ctx: &WestContext, topdir: &Path, cmd: &str) -> Result<Manifest, ExitCode> {
    Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default).map_err(|_| {
        ctx.log.err(
            &format!(
                "can't run west {cmd}; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug."
            ),
            true,
        );
        ExitCode::from(1)
    })
}

pub fn run_forall(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("forall") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("forall");
    };

    let mut command: Option<String> = None;
    let mut cwd_arg: Option<String> = None;
    let mut all = false;
    let mut groups: Vec<String> = Vec::new();
    let mut proj_args: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-c" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("west forall: error: argument -c: expected one argument");
                    return ExitCode::from(2);
                }
                command = Some(args[i].clone());
            }
            "-C" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("west forall: error: argument -C: expected one argument");
                    return ExitCode::from(2);
                }
                cwd_arg = Some(args[i].clone());
            }
            "-a" | "--all" => all = true,
            "-g" | "--group" => {
                i += 1;
                if i < args.len() {
                    groups.push(args[i].clone());
                }
            }
            other if !other.starts_with('-') => proj_args.push(other.to_string()),
            other => {
                eprintln!("west forall: error: unrecognized arguments: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let Some(cmd) = command else {
        eprintln!("west forall: error: the following arguments are required: -c");
        return ExitCode::from(2);
    };

    let mf = match load_manifest(ctx, topdir, "forall") {
        Ok(m) => m,
        Err(code) => return code,
    };
    let projects = match mf.get_projects(&proj_args, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };

    let mut failed = false;
    for p in projects {
        if !all && !mf.is_active(p) {
            continue;
        }
        if !groups.is_empty() && !groups.iter().any(|g| p.groups.iter().any(|x| x == g)) {
            continue;
        }
        let Some(ref ap) = p.abspath else { continue };

        ctx.log
            .banner(&format!("running \"{cmd}\" in {}:", name_and_path(p)));

        let cwd: PathBuf = match cwd_arg {
            Some(ref c) => {
                let p = PathBuf::from(c.as_str());
                if p.is_absolute() { p } else { ap.join(p) }
            }
            None => ap.clone(),
        };

        let mut child = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(&cmd);
            c
        } else {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&cmd);
            c
        };
        child
            .current_dir(cwd)
            .env("WEST_PROJECT_NAME", &p.name)
            .env("WEST_PROJECT_PATH", &p.path)
            .env("WEST_PROJECT_ABSPATH", ap.to_string_lossy().as_ref())
            .env("WEST_PROJECT_REVISION", &p.revision)
            .env("WEST_PROJECT_URL", p.url.as_deref().unwrap_or(""))
            .env("WEST_PROJECT_REMOTE", "origin");

        match child.status() {
            Ok(status) => {
                if !status.success() {
                    failed = true;
                }
            }
            Err(e) => {
                ctx.log.err(&format!("failed to run \"{cmd}\": {e}"), false);
                failed = true;
            }
        }
    }

    ExitCode::from(u8::from(failed))
}

const GREP_TOOLS: [&str; 3] = ["git-grep", "ripgrep", "grep"];

fn which(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let candidate = dir.join(format!("{exe}.exe"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            while let Some(&n) = chars.peek() {
                chars.next();
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn quote_sh_list(parts: &[String]) -> String {
    parts
        .iter()
        .map(|s| {
            if s.is_empty()
                || s.chars()
                    .any(|c| matches!(c, ' ' | '\t' | '\n' | '"' | '\''))
            {
                format!("\"{}\"", s.replace('"', "\\\""))
            } else {
                s.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn run_grep(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("grep") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("grep");
    };

    let mut tool_arg: Option<String> = None;
    let mut tool_path_arg: Option<String> = None;
    let mut project_filter: Vec<String> = Vec::new();
    let mut cmdline_args: Vec<String> = Vec::new();
    let mut after_dashes = false;
    let mut i = 0;
    while i < args.len() {
        if after_dashes {
            cmdline_args.push(args[i].clone());
            i += 1;
            continue;
        }
        match args[i].as_str() {
            "--" => after_dashes = true,
            "--tool" => {
                i += 1;
                if i < args.len() {
                    tool_arg = Some(args[i].clone());
                }
            }
            "--tool-path" => {
                i += 1;
                if i < args.len() {
                    tool_path_arg = Some(args[i].clone());
                }
            }
            "-p" | "--project" => {
                i += 1;
                if i < args.len() {
                    project_filter.push(args[i].clone());
                }
            }
            other => cmdline_args.push(other.to_string()),
        }
        i += 1;
    }

    let tool = tool_arg
        .or_else(|| {
            ctx.config
                .get("grep.tool", crate::cli::west::config::ConfigFile::All)
        })
        .unwrap_or_else(|| "git-grep".to_string());
    if !GREP_TOOLS.contains(&tool.as_str()) {
        ctx.log.err(
            &format!(
                "argument --tool: invalid choice: '{tool}' (choose from 'git-grep', 'ripgrep', 'grep')"
            ),
            true,
        );
        return ExitCode::from(2);
    }

    let tool_path: Option<PathBuf> = tool_path_arg
        .map(PathBuf::from)
        .or_else(|| {
            ctx.config
                .get(
                    &format!("grep.{tool}-path"),
                    crate::cli::west::config::ConfigFile::All,
                )
                .map(PathBuf::from)
        })
        .or_else(|| match tool.as_str() {
            "git-grep" => which("git"),
            "ripgrep" => which("rg").or_else(|| which("ripgrep")),
            "grep" => which("grep"),
            _ => None,
        });
    let Some(tool_exe) = tool_path else {
        ctx.log.err(
            &format!("grep tool \"{tool}\" not found, please use --tool-path"),
            true,
        );
        return ExitCode::from(1);
    };

    let mf = match load_manifest(ctx, topdir, "grep") {
        Ok(m) => m,
        Err(code) => return code,
    };

    let color = ctx
        .config
        .get("grep.color", crate::cli::west::config::ConfigFile::All)
        .unwrap_or_else(|| {
            if ctx.log.color_ui {
                "always".to_string()
            } else {
                "never".to_string()
            }
        });

    let configured_args = ctx
        .config
        .get(
            &format!("grep.{tool}-args"),
            crate::cli::west::config::ConfigFile::All,
        )
        .and_then(|v| shlex::split(&v))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            if tool == "grep" {
                vec!["--recursive".to_string()]
            } else {
                Vec::new()
            }
        });

    let mut command: Vec<String> = Vec::new();
    if tool == "git-grep" {
        command.push(tool_exe.to_string_lossy().into_owned());
        command.push("grep".to_string());
    } else {
        command.push(tool_exe.to_string_lossy().into_owned());
    }
    command.push(format!("--color={color}"));
    command.extend(configured_args);
    command.extend(cmdline_args);

    let only_active = project_filter.is_empty();
    let projects = match mf.get_projects(&project_filter, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };

    let mut failed = false;
    for p in projects {
        if only_active && !mf.is_active(p) {
            continue;
        }
        let Some(ref ap) = p.abspath else { continue };
        let output = Command::new(&command[0])
            .args(&command[1..])
            .current_dir(ap)
            .output();
        let out = match output {
            Ok(o) => o,
            Err(e) => {
                ctx.log
                    .err(&format!("{}: {e}", quote_sh_list(&command)), false);
                failed = true;
                continue;
            }
        };
        let code = out.status.code().unwrap_or(1);
        if code == 1 {
            continue;
        }
        ctx.log.banner(&format!("{}:", name_and_path(p)));
        if code != 0 {
            ctx.log.err(
                &format!(
                    "{}:\n{}",
                    quote_sh_list(&command),
                    String::from_utf8_lossy(&out.stderr)
                ),
                false,
            );
            failed = true;
        } else if !out.stdout.is_empty() && ctx.log.verbosity >= Verbosity::Inf {
            let text = String::from_utf8_lossy(&out.stdout);
            if std::io::stdout().is_terminal() {
                print!("{text}");
            } else {
                print!("{}", strip_ansi(&text));
            }
        }
    }

    ExitCode::from(u8::from(failed))
}

pub fn run_selfupdate(ctx: &WestContext, _args: &[String]) -> ExitCode {
    let Some(_) = ctx.topdir else {
        return ctx.no_workspace_error("selfupdate");
    };
    ctx.log.err(
        "Do not use. You can upgrade west with pip only from v0.6.0.",
        true,
    );
    ExitCode::from(1)
}
