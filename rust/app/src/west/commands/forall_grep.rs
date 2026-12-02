use std::process::{Command, ExitCode};

use crate::cli::west::commands::WestContext;
use crate::cli::west::git;
use crate::cli::west::help;
use crate::cli::west::manifest::{ImportFlag, Manifest, Project};

fn expand_project_vars(input: &str, p: &Project, ap: &std::path::Path) -> String {
    let vars = [
        ("WEST_PROJECT_NAME", p.name.as_str()),
        ("WEST_PROJECT_PATH", p.path.as_str()),
        ("WEST_PROJECT_REVISION", p.revision.as_str()),
        ("WEST_PROJECT_URL", p.url.as_deref().unwrap_or("")),
    ];
    let ap_s = ap.to_string_lossy();
    let posix_s = p.posixpath().unwrap_or_default();
    let groups_s = p.groups.join(",");
    let mut out = input.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("${{{k}}}"), v);
        out = out.replace(&format!("${k}"), v);
    }
    for (k, v) in [
        ("WEST_PROJECT_ABSPATH", ap_s.as_ref()),
        ("WEST_PROJECT_POSIXPATH", posix_s.as_str()),
        ("WEST_PROJECT_GROUPS", groups_s.as_str()),
    ] {
        out = out.replace(&format!("${{{k}}}"), v);
        out = out.replace(&format!("${k}"), v);
    }
    out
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

    let mut command_str: Option<String> = None;
    let mut all = false;
    let mut group: Option<String> = None;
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
                command_str = Some(args[i].clone());
            }
            "-a" | "--all" => all = true,
            "-g" | "--group" => {
                i += 1;
                if i < args.len() {
                    group = Some(args[i].clone());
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

    let Some(cmd) = command_str else {
        eprintln!("west forall: error: the following arguments are required: -c");
        return ExitCode::from(2);
    };

    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(_) => {
            ctx.log.err(
                "can't run west forall; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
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
        if !all && proj_args.is_empty() && !mf.is_active(p) {
            continue;
        }
        if let Some(ref g) = group
            && !p.groups.iter().any(|x| x == g)
        {
            continue;
        }
        let Some(ref ap) = p.abspath else { continue };
        ctx.log.banner(&format!("{} ({}):", p.name, p.path));
        let expanded = expand_project_vars(&cmd, p, ap);
        let Some(parts) = shlex::split(&expanded) else {
            ctx.log
                .err(&format!("invalid command syntax: {cmd}"), false);
            failed = true;
            continue;
        };
        let Some((prog, rest)) = parts.split_first() else {
            continue;
        };
        match prog.as_str() {
            "echo" => {
                println!("{}", rest.join(" "));
            }
            "pwd" => {
                println!("{}", ap.display());
            }
            "git" => {
                let arg_refs: Vec<&str> = rest.iter().map(String::as_str).collect();
                match git::run_git(ap, &arg_refs) {
                    Ok(out) => {
                        print!("{}", String::from_utf8_lossy(&out.stdout));
                        eprint!("{}", String::from_utf8_lossy(&out.stderr));
                        if !out.status.success() {
                            failed = true;
                        }
                    }
                    Err(e) => {
                        ctx.log.err(&e, false);
                        failed = true;
                    }
                }
            }
            other => {
                ctx.log.err(
                    &format!(
                        "forall command \"{other}\" is not a built-in/git command supported in standalone pure-Rust mode"
                    ),
                    false,
                );
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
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

    let mut all = false;
    let mut tool = "git-grep".to_string();
    let mut tool_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-a" | "--all" => all = true,
            "--tool" => {
                i += 1;
                if i < args.len() {
                    tool = args[i].clone();
                }
            }
            other => tool_args.push(other.to_string()),
        }
        i += 1;
    }

    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(_) => {
            ctx.log.err(
                "can't run west grep; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
    };

    for p in &mf.projects {
        if !p.is_cloned() {
            continue;
        }
        if !all && !mf.is_active(p) {
            continue;
        }
        let Some(ref ap) = p.abspath else { continue };
        let output = match tool.as_str() {
            "git-grep" => {
                let mut gargs: Vec<&str> = vec!["grep", "--line-number"];
                gargs.extend(tool_args.iter().map(String::as_str));
                git::run_git(ap, &gargs).ok()
            }
            "ripgrep" | "rg" => Command::new("rg")
                .args(&tool_args)
                .current_dir(ap)
                .output()
                .ok(),
            "grep" => Command::new("grep")
                .args(&tool_args)
                .current_dir(ap)
                .output()
                .ok(),
            other => {
                ctx.log
                    .err(&format!("unsupported grep tool \"{other}\""), true);
                return ExitCode::from(1);
            }
        };
        if let Some(out) = output
            && out.status.success()
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            if !txt.is_empty() {
                ctx.log.banner(&format!("{} ({}):", p.name, p.path));
                print!("{txt}");
            }
        }
    }
    ExitCode::SUCCESS
}

pub fn run_selfupdate(ctx: &WestContext, _args: &[String]) -> ExitCode {
    let Some(_) = ctx.topdir else {
        return ctx.no_workspace_error("selfupdate");
    };
    ctx.log.wrn(
        "\"west selfupdate\" is deprecated and has no effect; upgrade west using pip or your package manager.",
    );
    ExitCode::SUCCESS
}
