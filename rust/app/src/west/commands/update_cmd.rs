use std::collections::HashSet;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::git;
use crate::cli::west::help;
use crate::cli::west::yaml_io;
use crate::cli::west::manifest::{
    ImportFlag, Manifest, Project, QUAL_MANIFEST_REV_BRANCH, Submodules, is_group,
};

struct UpdateOpts {
    stats: bool,
    narrow: bool,
    keep_descendants: bool,
    rebase: bool,
    fetch_smart: bool,
    fetch_always: bool,
    fetch_opts: Vec<String>,
    submodules: bool,
    projects: Vec<String>,
    group_filter: Vec<String>,
    submodule_init_config: Vec<String>,
    name_cache: Option<String>,
    path_cache: Option<String>,
    auto_cache: Option<String>,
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

    let fetch_strategy = ctx
        .config
        .get("update.fetch", crate::cli::west::config::ConfigFile::All)
        .unwrap_or_else(|| "smart".to_string());
    let mut opts = UpdateOpts {
        stats: false,
        narrow: ctx.config.get_bool(
            "update.narrow",
            false,
            crate::cli::west::config::ConfigFile::All,
        ),
        keep_descendants: false,
        rebase: false,
        fetch_smart: fetch_strategy != "always",
        fetch_always: fetch_strategy == "always",
        fetch_opts: Vec::new(),
        submodules: true,
        projects: Vec::new(),
        group_filter: Vec::new(),
        submodule_init_config: Vec::new(),
        name_cache: ctx.config.get(
            "update.name-cache",
            crate::cli::west::config::ConfigFile::All,
        ),
        path_cache: ctx.config.get(
            "update.path-cache",
            crate::cli::west::config::ConfigFile::All,
        ),
        auto_cache: ctx.config.get(
            "update.auto-cache",
            crate::cli::west::config::ConfigFile::All,
        ),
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
                    opts.fetch_always = args[i] == "always";
                    opts.fetch_smart = !opts.fetch_always;
                }
            }
            "-o" | "--fetch-opt" => {
                i += 1;
                if i < args.len() {
                    opts.fetch_opts.push(args[i].clone());
                }
            }
            "--name-cache" => {
                i += 1;
                if i < args.len() {
                    opts.name_cache = Some(args[i].clone());
                }
            }
            "--path-cache" => {
                i += 1;
                if i < args.len() {
                    opts.path_cache = Some(args[i].clone());
                }
            }
            "--auto-cache" => {
                i += 1;
                if i < args.len() {
                    opts.auto_cache = Some(args[i].clone());
                }
            }
            s if s.starts_with("--name-cache=") => {
                opts.name_cache = Some(s["--name-cache=".len()..].to_string());
            }
            s if s.starts_with("--path-cache=") => {
                opts.path_cache = Some(s["--path-cache=".len()..].to_string());
            }
            s if s.starts_with("--auto-cache=") => {
                opts.auto_cache = Some(s["--auto-cache=".len()..].to_string());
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

            if update_project(ctx, topdir, proj, &opts).is_err() {
                ctx.log.dbg(&format!("{}: update failed", proj.name));
                failed.push(proj.name.clone());
            }
        }

        if !progressed || !mf.has_imports {
            break;
        }
    }

    if !failed.is_empty() {
        if failed.len() < 20 {
            let s = if failed.len() > 1 { "s" } else { "" };
            ctx.log.err(
                &format!("update failed for project{s} {}", failed.join(", ")),
                false,
            );
        } else {
            ctx.log
                .err("update failed for multiple projects; see above", false);
        }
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

fn native_path(p: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().replace('/', "\\"))
    } else {
        p
    }
}

fn expand_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix('~') {
        let rest = rest
            .strip_prefix('/')
            .or_else(|| rest.strip_prefix('\\'))
            .unwrap_or(rest);
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            return native_path(PathBuf::from(home).join(rest));
        }
    }
    native_path(PathBuf::from(raw))
}

fn project_auto_cache(proj: &Project, auto_cache: Option<&str>) -> Option<PathBuf> {
    let base = expand_path(auto_cache?);
    let url = proj.url.as_deref()?;
    let trimmed = url.trim_end_matches(['/', '\\']);
    let base_name = Path::new(trimmed)
        .file_name()?
        .to_string_lossy()
        .into_owned();
    let hash = format!("{:x}", md5::compute(url.as_bytes()));
    Some(base.join(base_name).join(hash))
}

fn project_cache(proj: &Project, opts: &UpdateOpts) -> Option<PathBuf> {
    if let Some(name_cache) = opts.name_cache.as_deref() {
        let candidate = native_path(expand_path(name_cache).join(&proj.name));
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    if let Some(path_cache) = opts.path_cache.as_deref() {
        let candidate = native_path(expand_path(path_cache).join(&proj.path));
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    project_auto_cache(proj, opts.auto_cache.as_deref())
}

fn cache_rev_type(proj: &Project, cache_dir: &Path) -> String {
    let out = match git::run_git(cache_dir, &["cat-file", "-t", &proj.revision]) {
        Ok(out) => out,
        Err(_) => return "other".to_string(),
    };
    if !out.status.success() {
        return "other".to_string();
    }
    let kind = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if kind == "blob" || kind == "tree" || kind == "tag" {
        return kind;
    }
    if kind != "commit" {
        return "other".to_string();
    }
    let out = match git::run_git(
        cache_dir,
        &[
            "rev-parse",
            "--verify",
            "--symbolic-full-name",
            &proj.revision,
        ],
    ) {
        Ok(out) => out,
        Err(_) => return "other".to_string(),
    };
    if !out.status.success() {
        return "other".to_string();
    }
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if name.starts_with("refs/heads") {
        "branch".to_string()
    } else if name.starts_with("refs/tags") {
        "tag".to_string()
    } else if name.is_empty() {
        "commit".to_string()
    } else {
        "other".to_string()
    }
}

fn handle_auto_cache(ctx: &WestContext, proj: &Project, opts: &UpdateOpts) -> Result<(), String> {
    let Some(auto_dir) = project_auto_cache(proj, opts.auto_cache.as_deref()) else {
        return Ok(());
    };
    if project_cache(proj, opts).as_deref() != Some(auto_dir.as_path()) {
        return Ok(());
    }
    let url = proj
        .url
        .as_deref()
        .ok_or_else(|| format!("project {} has no url", proj.name))?;
    if !auto_dir.exists() {
        let parent = auto_dir
            .parent()
            .ok_or_else(|| format!("invalid auto-cache path {}", auto_dir.display()))?;
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        let auto_s = auto_dir.to_string_lossy().into_owned();
        let out = git::run_git(parent, &["clone", "--mirror", "--", url, &auto_s])?;
        print_output(&out);
        if !out.status.success() {
            return Err(format!("cannot clone auto-cache for {}", proj.name));
        }
        let info = format!(
            "\nThe following local cache directory was automatically created by west:\n- Local Cache:  {}\n- Project Url:  {}\n",
            auto_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            url
        );
        fs::write(format!("{auto_s}.info"), info)
            .map_err(|e| format!("cannot write {auto_s}.info: {e}"))?;
    } else {
        if !opts.fetch_always {
            let rev_type = cache_rev_type(proj, &auto_dir);
            if rev_type == "tag" || rev_type == "commit" {
                ctx.log.dbg(&format!(
                    "{}: auto-cache already contains {} {}",
                    proj.name, rev_type, proj.revision
                ));
                return Ok(());
            }
        }
        let out = git::run_git(&auto_dir, &["remote", "update", "--prune"])?;
        print_output(&out);
    }
    Ok(())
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

    handle_auto_cache(ctx, proj, opts)?;
    let cache_dir = project_cache(proj, opts);

    let update_start = std::time::Instant::now();
    let mut stats: Vec<(&'static str, f64)> = Vec::new();

    let t_cloned = std::time::Instant::now();
    let is_cloned = git::is_git_repo(abspath);
    stats.push(("check if cloned", t_cloned.elapsed().as_secs_f64()));
    if !is_cloned {
        let t_init = std::time::Instant::now();
        if let Some(cache) = &cache_dir {
            ctx.log
                .small_banner(&format!("{}: cloning from {}", proj.name, cache.display()));
            let abspath_s = abspath.to_string_lossy().into_owned();
            let cache_s = cache.to_string_lossy().into_owned();
            let out = git::run_git(
                topdir,
                &[
                    "clone",
                    "--no-checkout",
                    "--origin",
                    "origin",
                    &cache_s,
                    &abspath_s,
                ],
            )?;
            print_output(&out);
            if !out.status.success() {
                return Err(format!("cannot clone {} from cache", proj.name));
            }
            git::git_stdout(abspath, &["remote", "set-url", "--", "origin", url])?;
            git::git_stdout(abspath, &["update-ref", "--no-deref", "HEAD", "HEAD"])?;
            let branches = git::git_stdout(
                abspath,
                &["for-each-ref", "--format=%(refname)", "refs/heads/*"],
            )?;
            for branch in branches.lines().map(str::trim).filter(|b| !b.is_empty()) {
                let _ = git::run_git(abspath, &["update-ref", "-d", branch]);
            }
        } else {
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
        }
        stats.push(("init", t_init.elapsed().as_secs_f64()));
    } else {
        let _ = git::run_git(abspath, &["remote", "set-url", "origin", url]);
    }

    handle_auto_cache(ctx, proj, opts)?;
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
        let fetch_url = project_auto_cache(proj, opts.auto_cache.as_deref())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| url.to_string());
        args.push(fetch_url);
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
    if proj.sha("HEAD").is_err() {
        let out = git::run_git(abspath, &["checkout", "--detach", QUAL_MANIFEST_REV_BRANCH])?;
        print_output(&out);
    }
    stats.push(("check HEAD is ok", t_head.elapsed().as_secs_f64()));
    let current_branch = git::git_stdout(abspath, &["rev-parse", "--abbrev-ref", "HEAD"])
        .unwrap_or_else(|_| "HEAD".to_string())
        .trim()
        .to_string();
    let detached = current_branch.is_empty() || current_branch == "HEAD";
    let is_ancestor = if detached {
        false
    } else {
        proj.is_ancestor_of(QUAL_MANIFEST_REV_BRANCH, &current_branch)
            .unwrap_or(false)
    };
    let t_strategy = std::time::Instant::now();
    if opts.keep_descendants && is_ancestor {
        ctx.log.inf(
            &format!(
                "west update: left descendant branch \"{current_branch}\" checked out; current status:"
            ),
            false,
        );
        let out = git::run_git(abspath, &["status"])?;
        print_output(&out);
    } else if opts.rebase && !detached {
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

/// `hx sync`: `west update` plus an `hx.lock` source lockfile.
///
/// Not a west built-in; this is the hx Phase 0 entry point
/// (dual-ecosystem registry RFC, EdgeC #647): one command that pulls
/// every manifest project and records the resolved commits in
/// `<topdir>/hx.lock` (lock-version 1, same shape as
/// module-registry `ci/sync_fallback.py`) for source-level
/// reproduction. `--no-lock` skips the lockfile; every other
/// argument is passed through to `update`.
pub fn run_sync(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("sync") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("sync");
    };
    let write_lock = !args.iter().any(|a| a == "--no-lock");
    let update_args: Vec<String> = args
        .iter()
        .filter(|a| a.as_str() != "--no-lock")
        .cloned()
        .collect();
    let code = run(ctx, &update_args);
    if code != ExitCode::SUCCESS || !write_lock {
        return code;
    }
    match write_hx_lock(ctx, topdir) {
        Ok(lock_path) => {
            ctx.log
                .inf(&format!("=== wrote {}", lock_path.display()), false);
            ExitCode::SUCCESS
        }
        Err(e) => {
            ctx.log.err(&format!("hx sync: failed to write hx.lock: {e}"), true);
            ExitCode::from(1)
        }
    }
}

fn write_hx_lock(ctx: &WestContext, topdir: &Path) -> Result<PathBuf, String> {
    let mf = Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default)?;
    let mut projects = Vec::new();
    for project in &mf.projects {
        if project.is_manifest_project {
            continue;
        }
        let commit = project.sha("HEAD").map_err(|e| {
            format!(
                "project {} is not synced ({}); hx.lock not written",
                project.name, e
            )
        })?;
        projects.push(serde_json::json!({
            "name": project.name,
            "url": project.url.clone().unwrap_or_default(),
            "revision": project.revision,
            "path": project.path,
            "commit": commit,
        }));
    }
    let lock = serde_json::json!({
        "lock-version": 1,
        "generated-by": "hx",
        "projects": projects,
    });
    let lock_path = topdir.join("hx.lock");
    fs::write(&lock_path, yaml_io::dump_yaml(&lock))
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    Ok(lock_path)
}
