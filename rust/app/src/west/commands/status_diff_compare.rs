use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::git;
use crate::cli::west::help;
use crate::cli::west::manifest::{ImportFlag, Manifest, QUAL_MANIFEST_REV_BRANCH};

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
    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(_) => {
            ctx.log.err(
                "can't run west status; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
    };
    let projects = match mf.get_projects(args, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };
    let mut exit_code = 0u8;
    for p in projects {
        let Some(ref ap) = p.abspath else { continue };
        if let Ok(out) = git::run_git(ap, &["status", "--short", "--branch"]) {
            let txt = String::from_utf8_lossy(&out.stdout);
            if !txt.trim().is_empty() {
                ctx.log.banner(&format!("{} ({}):", p.name, p.path));
                print!("{txt}");
            }
            if !out.status.success() {
                exit_code = 1;
            }
        }
    }
    ExitCode::from(exit_code)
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
    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(_) => {
            ctx.log.err(
                "can't run west diff; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
    };

    let (proj_args, git_extra): (&[String], &[String]) =
        if let Some(pos) = args.iter().position(|a| a == "--") {
            (&args[..pos], &args[pos + 1..])
        } else {
            (args, &[])
        };

    let projects = match mf.get_projects(proj_args, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };

    let mut had_diff = false;
    let mut count = 0usize;
    for p in projects {
        let Some(ref ap) = p.abspath else { continue };
        count += 1;
        let mut gargs: Vec<&str> = vec!["diff"];
        gargs.extend(git_extra.iter().map(String::as_str));
        if let Ok(out) = git::run_git(ap, &gargs) {
            let txt = String::from_utf8_lossy(&out.stdout);
            if !txt.is_empty() {
                had_diff = true;
                ctx.log.banner(&format!("{} ({}):", p.name, p.path));
                print!("{txt}");
            }
        }
    }
    if !had_diff {
        ctx.log
            .inf(&format!("Empty diff in {count} projects."), false);
    }
    ExitCode::SUCCESS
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
    let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(_) => {
            ctx.log.err(
                "can't run west compare; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
    };
    let proj_args: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    let projects = match mf.get_projects(&proj_args, true, true) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };
    for p in projects {
        if p.is_manifest_project {
            continue;
        }
        let Some(ref ap) = p.abspath else { continue };
        let head = p.sha("HEAD").unwrap_or_default();
        let mrev = p.sha(QUAL_MANIFEST_REV_BRANCH).unwrap_or_default();
        let dirty = git::run_git(ap, &["status", "--porcelain"])
            .is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty());
        if head != mrev || dirty {
            ctx.log.banner(&format!("{} ({}):", p.name, p.path));
            if head != mrev {
                ctx.log.inf(
                    &format!("HEAD ({head}) differs from manifest-rev ({mrev})"),
                    false,
                );
            }
            if dirty {
                ctx.log.inf("working tree has uncommitted changes", false);
            }
        }
    }
    ExitCode::SUCCESS
}
