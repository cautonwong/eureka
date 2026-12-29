//! `hx sync` = `west update` + `<topdir>/hx.lock` (lock-version 1).
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("git spawn");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn run_hx(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hx"))
        .args(args)
        .current_dir(cwd)
        .env("WEST_CONFIG_GLOBAL", cwd.join("global.ini"))
        .env("WEST_CONFIG_SYSTEM", cwd.join("system.ini"))
        .env("NO_COLOR", "1")
        .output()
        .expect("hx spawn")
}

#[test]
fn hx_sync_writes_lock_with_resolved_commit() {
    let tmp = TempDir::new().unwrap();
    // Remote project repo.
    let remote = tmp.path().join("remotes").join("proj");
    fs::create_dir_all(&remote).unwrap();
    run_git(&remote, &["init", "-b", "main"]);
    fs::write(remote.join("f.txt"), "hello\n").unwrap();
    run_git(&remote, &["add", "."]);
    run_git(&remote, &["commit", "-m", "initial"]);
    let head = run_git(&remote, &["rev-parse", "HEAD"]);

    // Workspace with a local manifest repo.
    let ws = tmp.path().join("ws");
    let manifest_dir = ws.join("manifest-repo");
    fs::create_dir_all(&manifest_dir).unwrap();
    fs::write(ws.join("global.ini"), "").unwrap();
    fs::write(ws.join("system.ini"), "").unwrap();
    fs::write(
        manifest_dir.join("west.yml"),
        format!(
            "manifest:\n  projects:\n    - name: proj\n      url: {}\n      revision: main\n      path: proj\n  self:\n    path: manifest-repo\n",
            remote.display()
        ),
    )
    .unwrap();

    let init = run_hx(&ws, &["init", "-l", "manifest-repo"]);
    assert!(init.status.success(), "init: {}", String::from_utf8_lossy(&init.stderr));

    let sync = run_hx(&ws, &["sync"]);
    assert!(sync.status.success(), "sync: {}", String::from_utf8_lossy(&sync.stderr));

    let lock = fs::read_to_string(ws.join("hx.lock")).expect("hx.lock written");
    assert!(lock.contains("lock-version: 1"), "{lock}");
    assert!(lock.contains("generated-by: hx"), "{lock}");
    assert!(lock.contains("name: proj"), "{lock}");
    assert!(lock.contains(&format!("commit: {head}")), "{lock}");
    assert_eq!(fs::read_to_string(ws.join("proj/f.txt")).unwrap(), "hello\n");

    // --no-lock syncs without rewriting the lockfile.
    fs::remove_file(ws.join("hx.lock")).unwrap();
    let sync2 = run_hx(&ws, &["sync", "--no-lock"]);
    assert!(sync2.status.success(), "sync --no-lock: {}", String::from_utf8_lossy(&sync2.stderr));
    assert!(!ws.join("hx.lock").exists());
}
