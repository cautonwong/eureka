use std::path::Path;
use std::process::{Command, Output};

pub fn run_git(cwd: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| format!("failed to run git {}: {e}", args.join(" ")))
}

pub fn git_stdout(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let out = run_git(cwd, args)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "git {} failed (status {}): {}",
            args.join(" "),
            out.status.code().unwrap_or(1),
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn is_git_repo(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    if path.join(".git").exists() {
        return true;
    }
    run_git(path, &["rev-parse", "--is-inside-work-tree"])
        .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
}

pub fn rev_parse_sha(cwd: &Path, rev: &str) -> Result<String, String> {
    let s = git_stdout(cwd, &["rev-parse", &format!("{rev}^{{commit}}")])?;
    Ok(s.trim().to_string())
}

pub fn is_ancestor_of(cwd: &Path, rev1: &str, rev2: &str) -> Result<bool, String> {
    let out = run_git(cwd, &["merge-base", "--is-ancestor", rev1, rev2])?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        other => Err(format!(
            "git merge-base --is-ancestor failed with status {other:?}"
        )),
    }
}

pub fn read_at(cwd: &Path, path: &str, rev: &str) -> Result<String, String> {
    git_stdout(cwd, &["show", &format!("{rev}:{path}")])
}

pub fn ls_tree_type(cwd: &Path, path: &str, rev: &str) -> Result<Option<String>, String> {
    let out = git_stdout(cwd, &["ls-tree", rev, path])?;
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(trimmed.split_whitespace().nth(1).map(String::from))
}

pub fn ls_tree_names(cwd: &Path, path: &str, rev: &str) -> Result<Vec<String>, String> {
    let target = format!("{rev}:{path}");
    let out = git_stdout(cwd, &["ls-tree", "--name-only", &target])?;
    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}
