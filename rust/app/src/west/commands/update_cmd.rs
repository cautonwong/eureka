use std::collections::HashSet;
use std::fs;
use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::git;
use crate::cli::west::help;
use crate::cli::west::manifest::{
    ImportFlag, Manifest, Project, QUAL_MANIFEST_REV_BRANCH, Submodules,
};

struct UpdateOpts {
    stats: bool,
    narrow: bool,
    keep_descendants: bool,
    rebase: bool,
    fetch_smart: bool,
    fetch_opts: Vec<String>,
    submodules: bool,
    projects: Vec<String>,
}

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("update") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("update");
    };

    let mut opts = UpdateOpts {
        stats: false,
        narrow: ctx.config.get_bool(
            "update.narrow",
            false,
            crate::cli::west::config::ConfigFile::All,
        ),
        keep_descendants: false,
        rebase: false,
        fetch_smart: true,
        fetch_opts: Vec::new(),
        submodules: true,
        projects: Vec::new(),
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--stats" => opts.stats = true,
            "-n" | "--narrow" => opts.narrow = true,
            "-k" | "--keep-descendants" => opts.keep_descendants = true,
            "-r" | "--rebase" => opts.rebase = true,
            "--submodules" => opts.submodules = true,
            "--no-submodules" => opts.submodules = false,
            "-f" | "--fetch" => {
                i += 1;
                if i < args.len() {
                    opts.fetch_smart = args[i] != "always";
                }
            }
            "-o" | "--fetch-opt" => {
                i += 1;
                if i < args.len() {
                    opts.fetch_opts.push(args[i].clone());
                }
            }
            "--name-cache" | "--path-cache" | "-g" | "--group-filter" => {
                i += 1;
            }
            other if !other.starts_with('-') => opts.projects.push(other.to_string()),
            other => {
                eprintln!("west update: error: unrecognized arguments: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let mut updated: HashSet<String> = HashSet::new();
    let mut failed: Vec<String> = Vec::new();

    // Iterative loop: updating a project may enable new project-level `import:` entries!
    for _pass in 0..8 {
        let mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default)
            .or_else(|_| Manifest::from_topdir(topdir, &ctx.config, ImportFlag::IgnoreProjects))
        {
            Ok(m) => m,
            Err(e) => {
                ctx.log.err(&e, true);
                return ExitCode::from(1);
            }
        };

        let targets = match mf.get_projects(&opts.projects, true, false) {
            Ok(ps) => ps,
            Err(e) => {
                ctx.log.err(&e, true);
                return ExitCode::from(1);
            }
        };

        let mut progressed = false;
        for proj in targets {
            if proj.is_manifest_project {
                continue;
            }
            if opts.projects.is_empty() && !mf.is_active(proj) {
                continue;
            }
            if updated.contains(&proj.name) {
                continue;
            }
            updated.insert(proj.name.clone());
            progressed = true;

            if let Err(e) = update_project(ctx, proj, &opts) {
                ctx.log
                    .err(&format!("failed to update {}: {e}", proj.name), false);
                failed.push(proj.name.clone());
            }
        }

        if !progressed || !mf.has_imports {
            break;
        }
    }

    if !failed.is_empty() {
        ctx.log.err(
            &format!("update failed for project(s): {}", failed.join(", ")),
            true,
        );
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn update_project(ctx: &WestContext, proj: &Project, opts: &UpdateOpts) -> Result<(), String> {
    let abspath = proj
        .abspath
        .as_ref()
        .ok_or_else(|| format!("project {} has no path", proj.name))?;
    let url = proj
        .url
        .as_deref()
        .ok_or_else(|| format!("project {} has no url", proj.name))?;

    ctx.log
        .banner(&format!("updating {} ({}):", proj.name, proj.path));

    if !git::is_git_repo(abspath) {
        fs::create_dir_all(abspath)
            .map_err(|e| format!("cannot create {}: {e}", abspath.display()))?;
        git::git_stdout(abspath, &["init"])?;
        git::git_stdout(abspath, &["remote", "add", "origin", url])?;
    } else {
        // Ensure origin URL matches manifest
        let _ = git::run_git(abspath, &["remote", "set-url", "origin", url]);
    }

    // Fetch if needed (always fetch when not smart or revision isn't an existing commit SHA)
    let have_sha =
        opts.fetch_smart && is_full_sha(&proj.revision) && proj.sha(&proj.revision).is_ok();
    if !have_sha {
        let mut fetch_args: Vec<String> = vec!["fetch".into(), "--tags".into()];
        if let Some(depth) = proj.clone_depth {
            fetch_args.push(format!("--depth={depth}"));
        }
        fetch_args.extend(opts.fetch_opts.clone());
        fetch_args.push(url.to_string());
        if opts.narrow {
            fetch_args.push(proj.revision.clone());
        } else {
            fetch_args.push(format!("+{}:{}", proj.revision, QUAL_MANIFEST_REV_BRANCH));
        }
        let arg_refs: Vec<&str> = fetch_args.iter().map(String::as_str).collect();
        let out = git::run_git(abspath, &arg_refs)?;
        if !out.status.success() {
            // Fallback to plain fetch of revision into FETCH_HEAD
            let mut fb_args: Vec<String> = vec!["fetch".into()];
            if let Some(depth) = proj.clone_depth {
                fb_args.push(format!("--depth={depth}"));
            }
            fb_args.extend(opts.fetch_opts.clone());
            fb_args.push(url.to_string());
            fb_args.push(proj.revision.clone());
            let fb_refs: Vec<&str> = fb_args.iter().map(String::as_str).collect();
            git::git_stdout(abspath, &fb_refs)?;
            let sha = git::rev_parse_sha(abspath, "FETCH_HEAD")?;
            git::git_stdout(abspath, &["update-ref", QUAL_MANIFEST_REV_BRANCH, &sha])?;
        } else if opts.narrow {
            let sha = git::rev_parse_sha(abspath, "FETCH_HEAD")?;
            git::git_stdout(abspath, &["update-ref", QUAL_MANIFEST_REV_BRANCH, &sha])?;
        }
    } else {
        let sha = proj.sha(&proj.revision)?;
        git::git_stdout(abspath, &["update-ref", QUAL_MANIFEST_REV_BRANCH, &sha])?;
    }

    let head_ok = proj.sha("HEAD").is_ok();
    if opts.keep_descendants
        && head_ok
        && proj
            .is_ancestor_of(QUAL_MANIFEST_REV_BRANCH, "HEAD")
            .unwrap_or(false)
    {
        ctx.log.inf(
            &format!(
                "{}: HEAD is a descendant of manifest-rev; keeping",
                proj.name
            ),
            false,
        );
    } else if opts.rebase && head_ok {
        git::git_stdout(abspath, &["rebase", QUAL_MANIFEST_REV_BRANCH])?;
    } else {
        git::git_stdout(abspath, &["checkout", "--detach", QUAL_MANIFEST_REV_BRANCH])?;
    }

    if opts.submodules {
        match &proj.submodules {
            Submodules::Bool(false) => {}
            Submodules::Bool(true) => {
                if abspath.join(".gitmodules").is_file() {
                    let _ =
                        git::run_git(abspath, &["submodule", "update", "--init", "--recursive"]);
                }
            }
            Submodules::List(subs) => {
                for s in subs {
                    let _ =
                        git::run_git(abspath, &["submodule", "update", "--init", "--", &s.path]);
                }
            }
        }
    }

    let _ = opts.stats;
    Ok(())
}

fn is_full_sha(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}
