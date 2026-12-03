use std::io::IsTerminal;
use std::process::ExitCode;

use crate::cli::west::commands::{WestContext, list_cmd};
use crate::cli::west::git;
use crate::cli::west::help;
use crate::cli::west::log::Verbosity;
use crate::cli::west::manifest::{ImportFlag, Manifest, Project, QUAL_MANIFEST_REV_BRANCH};

fn name_and_path(p: &Project) -> String {
    format!("{} ({})", p.name, p.path)
}

fn has_nonempty_status(p: &Project) -> bool {
    p.abspath.as_ref().is_some_and(|ap| {
        git::run_git(ap, &["status", "--porcelain"])
            .is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
    })
}

fn has_checked_out_branch(p: &Project) -> bool {
    p.abspath.as_ref().is_some_and(|ap| {
        git::run_git(ap, &["branch", "--show-current"]).is_ok_and(|o| {
            o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty()
        })
    })
}

fn print_git_output(out: &std::process::Output) {
    let strip = !std::io::stdout().is_terminal();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if strip {
        print!("{}", strip_ansi(&stdout));
        eprint!("{}", strip_ansi(&stderr));
    } else {
        print!("{stdout}");
        eprint!("{stderr}");
    }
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

fn load_manifest(
    ctx: &WestContext,
    topdir: &std::path::Path,
    cmd: &str,
) -> Result<Manifest, ExitCode> {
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

pub fn run_status(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("status") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("status");
    };
    let mf = match load_manifest(ctx, topdir, "status") {
        Ok(m) => m,
        Err(code) => return code,
    };

    let mut all = false;
    let mut proj_names = Vec::new();
    let mut git_args = Vec::new();
    for a in args {
        match a.as_str() {
            "-a" | "--all" => all = true,
            s if s.starts_with('-') => git_args.push(s.to_string()),
            s => proj_names.push(s.to_string()),
        }
    }

    let projects = match mf.get_projects(&proj_names, true, true) {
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
        if ctx.log.verbosity < Verbosity::Dbg && !has_nonempty_status(p) {
            continue;
        }
        ctx.log.banner(&format!("status of {}:", name_and_path(p)));
        let Some(ref ap) = p.abspath else { continue };
        let mut gargs: Vec<&str> = vec!["status"];
        gargs.extend(git_args.iter().map(String::as_str));
        match git::run_git(ap, &gargs) {
            Ok(out) => {
                print_git_output(&out);
                if !out.status.success() {
                    failed = true;
                }
            }
            Err(e) => {
                ctx.log.err(&e, true);
                failed = true;
            }
        }
    }
    ExitCode::from(u8::from(failed))
}

pub fn run_diff(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("diff") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("diff");
    };
    let mf = match load_manifest(ctx, topdir, "diff") {
        Ok(m) => m,
        Err(code) => return code,
    };

    let mut all = false;
    let mut manifest_flag = false;
    let mut proj_names = Vec::new();
    let mut git_args = Vec::new();
    let mut after_dashes = false;
    for a in args {
        if after_dashes {
            git_args.push(a.clone());
            continue;
        }
        match a.as_str() {
            "--" => after_dashes = true,
            "-a" | "--all" => all = true,
            "-m" | "--manifest" => manifest_flag = true,
            s if s.starts_with('-') => git_args.push(s.to_string()),
            s => proj_names.push(s.to_string()),
        }
    }

    let projects = match mf.get_projects(&proj_names, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };

    let mut failed = false;
    let mut no_diff = 0usize;
    for p in projects {
        if !all && !mf.is_active(p) {
            continue;
        }
        let Some(ref ap) = p.abspath else { continue };
        let mut gargs: Vec<String> = vec![
            "diff".into(),
            format!("--src-prefix={}/", p.path),
            format!("--dst-prefix={}/", p.path),
            "--exit-code".into(),
        ];
        if ctx.log.color_ui {
            gargs.push("--color=always".into());
        }
        if manifest_flag && !p.is_manifest_project {
            gargs.push("manifest-rev".into());
        }
        gargs.extend(git_args.iter().cloned());
        let arg_refs: Vec<&str> = gargs.iter().map(String::as_str).collect();
        match git::run_git(ap, &arg_refs) {
            Ok(out) => {
                let code = out.status.code().unwrap_or(1);
                let some_diff = code == 1 || (code == 0 && !out.stdout.is_empty());
                if !some_diff {
                    no_diff += 1;
                }
                if some_diff || ctx.log.verbosity >= Verbosity::Dbg {
                    ctx.log.banner(&format!("diff for {}:", name_and_path(p)));
                    let strip = !std::io::stdout().is_terminal();
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    if strip {
                        ctx.log.inf(&strip_ansi(&stdout), false);
                        ctx.log.inf(&strip_ansi(&stderr), false);
                    } else {
                        ctx.log.inf(&stdout, false);
                        ctx.log.inf(&stderr, false);
                    }
                }
                if code > 1 {
                    failed = true;
                }
            }
            Err(e) => {
                ctx.log.err(&e, true);
                failed = true;
            }
        }
    }

    if failed {
        ExitCode::from(1)
    } else {
        if ctx.log.verbosity <= Verbosity::Inf {
            ctx.log
                .inf(&format!("Empty diff in {no_diff} projects."), false);
        }
        ExitCode::SUCCESS
    }
}

pub fn run_compare(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("compare") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("compare");
    };
    let mf = match load_manifest(ctx, topdir, "compare") {
        Ok(m) => m,
        Err(code) => return code,
    };

    let mut all = false;
    let mut exit_code = false;
    let mut ignore_branches: Option<bool> = None;
    let mut format: Option<String> = None;
    let mut proj_names = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-a" | "--all" => all = true,
            "--exit-code" => exit_code = true,
            "--ignore-branches" => ignore_branches = Some(true),
            "--no-ignore-branches" => ignore_branches = Some(false),
            "-f" | "--format" => {
                i += 1;
                if i < args.len() {
                    format = Some(args[i].clone());
                }
            }
            s if s.starts_with("--format=") => {
                format = Some(s["--format=".len()..].to_string());
            }
            s if s.starts_with('-') => {}
            s => proj_names.push(s.to_string()),
        }
        i += 1;
    }
    let ignore_branches = ignore_branches.unwrap_or_else(|| {
        ctx.config.get_bool(
            "compare.ignore-branches",
            false,
            crate::cli::west::config::ConfigFile::All,
        )
    });

    let projects = match mf.get_projects(&proj_names, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };

    let mut failed = false;
    let mut printed = false;
    for p in projects {
        if !all && !mf.is_active(p) {
            continue;
        }
        if p.is_manifest_project {
            if has_nonempty_status(p) {
                if compare_one(ctx, p, &mf, format.as_deref()).is_err() {
                    failed = true;
                }
                printed = true;
            }
            continue;
        }
        let head = p.sha("HEAD").ok();
        let mrev = p.sha(QUAL_MANIFEST_REV_BRANCH).ok();
        let needs_output = ctx.log.verbosity >= Verbosity::Dbg
            || (!ignore_branches && has_checked_out_branch(p))
            || head != mrev
            || has_nonempty_status(p);
        if !needs_output {
            continue;
        }
        if compare_one(ctx, p, &mf, format.as_deref()).is_err() {
            failed = true;
        }
        printed = true;
    }

    if failed || (exit_code && printed) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn compare_one(
    ctx: &WestContext,
    p: &Project,
    mf: &Manifest,
    format: Option<&str>,
) -> Result<(), String> {
    if let Some(fmt) = format {
        let line = list_cmd::render_format(fmt, p, mf, false)?;
        ctx.log.inf(&line, false);
        return Ok(());
    }

    ctx.log.banner(&format!("{}:", name_and_path(p)));
    if !p.is_manifest_project {
        let head_info = rev_info(p, "HEAD")?;
        let manifest_rev_info = rev_info(p, QUAL_MANIFEST_REV_BRANCH)?;
        ctx.log
            .small_banner(&format!("manifest-rev: {manifest_rev_info}"));
        ctx.log
            .inf(&format!("            HEAD: {head_info}"), false);
    }
    let ap = p
        .abspath
        .as_ref()
        .ok_or_else(|| format!("project {} has no abspath", p.name))?;
    let out = git::run_git(ap, &["status"])?;
    ctx.log.small_banner("status:");
    let text = String::from_utf8_lossy(&out.stdout);
    let indented = text
        .trim_end()
        .lines()
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("    {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    ctx.log.inf(&indented, false);
    Ok(())
}

fn rev_info(p: &Project, rev: &str) -> Result<String, String> {
    let ap = p
        .abspath
        .as_ref()
        .ok_or_else(|| format!("project {} has no abspath", p.name))?;
    let out = git::run_git(
        ap,
        &[
            "log",
            "-1",
            "--color=never",
            "--pretty=%h%d %s",
            "--decorate-refs-exclude=refs/heads/manifest-rev",
            rev,
        ],
    )?;
    let title = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(title
        .replace("(HEAD) ", "")
        .replace("(HEAD, ", "(")
        .replace("(HEAD -> ", "("))
}
