use std::collections::HashSet;
use std::io::IsTerminal;
use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::git;
use crate::cli::west::help;
use crate::cli::west::manifest::{
    ImportFlag, Manifest, Project, QUAL_MANIFEST_REV_BRANCH, Submodules, is_group,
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
    group_filter: Vec<String>,
    submodule_init_config: Vec<String>,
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
        group_filter: Vec::new(),
        submodule_init_config: Vec::new(),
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
            "--name-cache" | "--path-cache" => {
                i += 1;
            }
            "--submodule-init-config" => {
                i += 1;
                if i < args.len() {
                    opts.submodule_init_config.push(args[i].clone());
                }
            }
            "-g" | "--group-filter" | "--gf" => {
                i += 1;
                if i < args.len() {
                    opts.group_filter.push(args[i].clone());
                }
            }
            s if s.starts_with("--group-filter=") => {
                opts.group_filter
                    .push(s["--group-filter=".len()..].to_string());
            }
            s if s.starts_with("--gf=") => {
                opts.group_filter.push(s["--gf=".len()..].to_string());
            }
            "-x" | "--exclude-west" => {}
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
        let mut mf = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default)
            .or_else(|_| Manifest::from_topdir(topdir, &ctx.config, ImportFlag::IgnoreProjects))
        {
            Ok(m) => m,
            Err(e) => {
                ctx.log.err(&e, true);
                return ExitCode::from(1);
            }
        };
        for item in &opts.group_filter {
            for part in item.split(',') {
                let part = part.trim();
                let (enable, name) = if let Some(g) = part.strip_prefix('-') {
                    (false, g)
                } else if let Some(g) = part.strip_prefix('+') {
                    (true, g)
                } else {
                    ctx.log.err(
                        &format!("invalid --group-filter item {part}: must start with - or +"),
                        true,
                    );
                    return ExitCode::from(1);
                };
                if !is_group(name) {
                    ctx.log.err(
                        &format!(
                            "invalid --group-filter item {part}: \"{name}\" is not a valid group name"
                        ),
                        true,
                    );
                    return ExitCode::from(1);
                }
                if enable {
                    mf.disabled_groups.remove(name);
                } else {
                    mf.disabled_groups.insert(name.to_string());
                }
            }
        }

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

            if let Err(e) = update_project(ctx, topdir, proj, &opts) {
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

fn print_output(out: &std::process::Output) {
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

fn update_project(
    ctx: &WestContext,
    topdir: &std::path::Path,
    proj: &Project,
    opts: &UpdateOpts,
) -> Result<(), String> {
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

    let update_start = std::time::Instant::now();
    let mut stats: Vec<(&'static str, f64)> = Vec::new();

    let t_cloned = std::time::Instant::now();
    let is_cloned = git::is_git_repo(abspath);
    stats.push(("check if cloned", t_cloned.elapsed().as_secs_f64()));
    if !is_cloned {
        let t_init = std::time::Instant::now();
        ctx.log
            .small_banner(&format!("{}: initializing", proj.name));
        let abspath_s = abspath.to_string_lossy().into_owned();
        let out = git::run_git(
            topdir,
            &["init", "--initial-branch=init_placeholder", &abspath_s],
        )?;
        print_output(&out);
        if !out.status.success() {
            return Err("git init failed".to_string());
        }
        git::git_stdout(abspath, &["remote", "add", "--", "origin", url])?;
        stats.push(("init", t_init.elapsed().as_secs_f64()));
    } else {
        let _ = git::run_git(abspath, &["remote", "set-url", "origin", url]);
    }

    let t_fetch = std::time::Instant::now();
    let rev = proj.revision.clone();
    let is_sha = is_full_sha(&rev);
    let have_sha = opts.fetch_smart && is_sha && proj.sha(&rev).is_ok();
    if !have_sha {
        ctx.log
            .small_banner(&format!("{}: fetching, need revision {rev}", proj.name));
        let refspec = if is_sha && !opts.narrow {
            "refs/heads/*:refs/west/*".to_string()
        } else {
            rev.clone()
        };
        let mut args: Vec<String> = vec!["fetch".into(), "-f".into()];
        if !opts.narrow {
            args.push("--tags".into());
        }
        if let Some(depth) = proj.clone_depth {
            args.push("--depth".into());
            args.push(depth.to_string());
        }
        args.extend(opts.fetch_opts.clone());
        args.push("--".into());
        args.push(url.to_string());
        args.push(refspec);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = git::run_git(abspath, &arg_refs)?;
        print_output(&out);
        if !out.status.success() {
            return Err(format!(
                "git fetch failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let sha = if is_sha && !opts.narrow {
            proj.sha(&rev)?
        } else {
            git::rev_parse_sha(abspath, "FETCH_HEAD^{commit}")?
        };
        git::git_stdout(abspath, &["update-ref", QUAL_MANIFEST_REV_BRANCH, &sha])?;
    } else {
        let sha = proj.sha(&rev)?;
        git::git_stdout(abspath, &["update-ref", QUAL_MANIFEST_REV_BRANCH, &sha])?;
    }
    stats.push(("fetch", t_fetch.elapsed().as_secs_f64()));

    let t_head = std::time::Instant::now();
    let mut head_ok = proj.sha("HEAD").is_ok();
    if !head_ok {
        let out = git::run_git(abspath, &["checkout", "--detach", QUAL_MANIFEST_REV_BRANCH])?;
        print_output(&out);
        head_ok = proj.sha("HEAD").is_ok();
    }
    stats.push(("check HEAD is ok", t_head.elapsed().as_secs_f64()));
    let current_branch = git::git_stdout(abspath, &["rev-parse", "--abbrev-ref", "HEAD"])
        .unwrap_or_else(|_| "HEAD".to_string())
        .trim()
        .to_string();
    let t_strategy = std::time::Instant::now();
    if opts.keep_descendants
        && head_ok
        && proj
            .is_ancestor_of(QUAL_MANIFEST_REV_BRANCH, "HEAD")
            .unwrap_or(false)
    {
        ctx.log.inf(
            &format!(
                "west update: left descendant branch \"{current_branch}\" checked out; current status:"
            ),
            false,
        );
        let out = git::run_git(abspath, &["status"])?;
        print_output(&out);
    } else if opts.rebase && head_ok {
        let sha = proj.sha(QUAL_MANIFEST_REV_BRANCH)?;
        ctx.log.inf(
            &format!("west update: rebasing to manifest-rev {sha}"),
            false,
        );
        let out = git::run_git(abspath, &["rebase", "manifest-rev"])?;
        print_output(&out);
        if !out.status.success() {
            return Err("git rebase failed".to_string());
        }
    } else {
        let sha = proj.sha(QUAL_MANIFEST_REV_BRANCH)?;
        let out = git::run_git(abspath, &["checkout", "--detach", &sha])?;
        print_output(&out);
        if !out.status.success() {
            return Err("git checkout failed".to_string());
        }
        post_checkout_help(ctx, proj, &current_branch);
    }
    stats.push((
        "checkout new manifest-rev",
        t_strategy.elapsed().as_secs_f64(),
    ));

    let t_submodules = std::time::Instant::now();
    if opts.submodules {
        let mut pre: Vec<String> = Vec::new();
        for cfg in &opts.submodule_init_config {
            pre.push("-c".to_string());
            pre.push(cfg.clone());
        }
        match &proj.submodules {
            Submodules::Bool(false) => {}
            Submodules::Bool(true) => {
                if abspath.join(".gitmodules").is_file() {
                    let mut args = pre.clone();
                    args.extend(["submodule", "update", "--init", "--recursive"].map(String::from));
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    let _ = git::run_git(abspath, &refs);
                }
            }
            Submodules::List(subs) => {
                for s in subs {
                    let mut args = pre.clone();
                    args.extend(
                        ["submodule", "update", "--init", "--", s.path.as_str()].map(String::from),
                    );
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    let _ = git::run_git(abspath, &refs);
                }
            }
        }
    }
    stats.push(("update submodules", t_submodules.elapsed().as_secs_f64()));

    if opts.stats {
        let total = update_start.elapsed().as_secs_f64();
        let measured: f64 = stats.iter().map(|(_, seconds)| *seconds).sum();
        ctx.log.inf("performance statistics:", false);
        for (name, seconds) in &stats {
            ctx.log.inf(&format!("  {name}: {seconds:.6} sec"), false);
        }
        ctx.log.inf(
            &format!("  other work: {:.6} sec", (total - measured).max(0.0)),
            false,
        );
        ctx.log.inf(&format!("  TOTAL: {total:.6} sec"), false);
    }
    Ok(())
}

fn post_checkout_help(ctx: &WestContext, proj: &Project, branch: &str) {
    if branch.is_empty() || branch == "HEAD" {
        return;
    }
    ctx.log.wrn(&format!(
        "left behind {} branch \"{}\"; to switch back to it (fast forward):\n  git -C {} checkout {}",
        proj.name, branch, proj.path, branch
    ));
}

fn is_full_sha(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}
