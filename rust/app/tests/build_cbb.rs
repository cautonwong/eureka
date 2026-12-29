//! `hx build` (sync + command + build record) and `hx cbb resolve`
//! (registry/BOM solver) end-to-end tests with fake repos/registries.
use std::fs;
use std::path::{Path, PathBuf};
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
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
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

/// Workspace with one fake project whose "build" is a shell one-liner.
fn fake_workspace(tmp: &TempDir) -> (PathBuf, String) {
    let remote = tmp.path().join("remotes").join("proj");
    fs::create_dir_all(&remote).unwrap();
    run_git(&remote, &["init", "-b", "main"]);
    fs::write(remote.join("f.txt"), "hello\n").unwrap();
    run_git(&remote, &["add", "."]);
    run_git(&remote, &["commit", "-m", "initial"]);
    let head = run_git(&remote, &["rev-parse", "HEAD"]);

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
    assert!(
        init.status.success(),
        "init: {}",
        String::from_utf8_lossy(&init.stderr)
    );
    (ws, head)
}

#[test]
fn hx_build_syncs_runs_and_records() {
    let tmp = TempDir::new().unwrap();
    let (ws, head) = fake_workspace(&tmp);

    // Default build syncs first, then runs the command in the project.
    let build = run_hx(
        &ws,
        &[
            "build",
            "--project",
            "proj",
            "--artifact",
            "out.bin",
            "--",
            "sh",
            "-c",
            "printf 'hi' > out.bin",
        ],
    );
    assert!(
        build.status.success(),
        "build: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(ws.join("hx.lock").is_file(), "sync wrote hx.lock");
    assert_eq!(fs::read_to_string(ws.join("proj/out.bin")).unwrap(), "hi");

    let record = fs::read_to_string(ws.join("hx-build-record.yaml")).unwrap();
    assert!(record.contains("record-version: 1"), "{record}");
    assert!(record.contains("status: success"), "{record}");
    assert!(record.contains(&format!("commit: {head}")), "{record}");
    assert!(record.contains("path: out.bin"), "{record}");
    // sha256("hi")
    assert!(
        record.contains(
            "sha256: 8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4"
        ),
        "{record}"
    );
    assert!(record.contains("started-at:"), "{record}");
    assert!(record.contains("exit-code: 0"), "{record}");
}

#[test]
fn hx_build_failure_is_recorded_and_exit_code_passed_through() {
    let tmp = TempDir::new().unwrap();
    let (ws, _head) = fake_workspace(&tmp);

    let build = run_hx(&ws, &["build", "--", "sh", "-c", "exit 3"]);
    assert_eq!(build.status.code(), Some(3));
    let record = fs::read_to_string(ws.join("hx-build-record.yaml")).unwrap();
    assert!(record.contains("status: failed"), "{record}");
    assert!(record.contains("exit-code: 3"), "{record}");

    // A missing declared artifact fails an otherwise successful build.
    let build = run_hx(
        &ws,
        &["build", "--no-sync", "--artifact", "nope.bin", "--", "true"],
    );
    assert_eq!(build.status.code(), Some(1));
    let record = fs::read_to_string(ws.join("hx-build-record.yaml")).unwrap();
    assert!(record.contains("status: failed"), "{record}");
    assert!(record.contains("artifact nope.bin"), "{record}");
}

#[test]
fn hx_build_no_sync_refuses_unsynced_workspace() {
    let tmp = TempDir::new().unwrap();
    let (ws, _head) = fake_workspace(&tmp);

    // Nothing synced yet: --no-sync must fail closed, not build.
    let build = run_hx(&ws, &["build", "--no-sync", "--", "true"]);
    assert_eq!(build.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&build.stderr).contains("not synced"),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(!ws.join("hx-build-record.yaml").exists());
}

/// Minimal module-registry checkout: cbb-app -> cbb-base>=2026.12.
fn fake_registry(tmp: &TempDir, overrides: &str) -> PathBuf {
    let root = tmp.path().join("registry-checkout");
    let commit = |n: u8| format!("{n:02x}").repeat(20);
    fs::create_dir_all(root.join("registry/shared")).unwrap();
    fs::create_dir_all(root.join("registry/linux")).unwrap();
    fs::create_dir_all(root.join("boms/2026.12")).unwrap();
    fs::write(
        root.join("registry/shared/cbb-base.yaml"),
        format!(
            "id: cbb-base\nname: base\nkind: shared\ndescription: >-\n  base layer\n  folded text\nlicense: Apache-2.0\nsource:\n  repo: https://github.com/example/base\n  path: foundation\nrequires: []\nreleases:\n  - version: \"2026.11\"\n    commit: {}\n    status: released\n    date: \"2026-11-01\"\n  - version: \"2026.12\"\n    commit: {}\n    status: released\n    date: \"2026-12-01\"\n",
            commit(0x11),
            commit(0x12)
        ),
    )
    .unwrap();
    fs::write(
        root.join("registry/linux/cbb-app.yaml"),
        format!(
            "id: cbb-app\nname: app\nkind: linux\ndescription: app\nlicense: Apache-2.0\nsource:\n  repo: https://github.com/example/app\n  path: targets/app\nrequires:\n  - cbb-base@>=2026.12\nreleases:\n  - version: \"2026.12\"\n    commit: {}\n    status: released\n    date: \"2026-12-01\"\n",
            commit(0x22)
        ),
    )
    .unwrap();
    fs::write(
        root.join("boms/2026.12/bom.yaml"),
        format!(
            "id: bom-2026.12\nversion: \"2026.12\"\nstatus: candidate\ndate: \"2026-12-28\"\npins:\n  - repo: https://github.com/example/app\n    commit: {}\n    role: test\ncomponents:\n  - cbb: cbb-app\n    version: \"2026.12\"\n    commit: {}\noverrides: {overrides}\nverification:\n  - check: test\n    result: pass\n    evidence: test\n    date: \"2026-12-28\"\n",
            commit(0x22),
            commit(0x22)
        ),
    )
    .unwrap();
    root
}

#[test]
fn hx_cbb_resolve_normal_diamond_and_expired_override() {
    let tmp = TempDir::new().unwrap();
    let root = fake_registry(&tmp, "[]");
    let root_s = root.to_string_lossy().into_owned();

    // Normal: BOM pin + transitive requires.
    let out = run_hx(
        tmp.path(),
        &["cbb", "resolve", "--registry", &root_s, "--bom", "2026.12"],
    );
    assert!(
        out.status.success(),
        "resolve: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("cbb: cbb-app"), "{stdout}");
    assert!(stdout.contains("cbb: cbb-base"), "{stdout}");
    assert!(stdout.contains("version: '2026.12'"), "{stdout}");

    // Diamond: root demand cbb-base==2026.11 vs cbb-app's >=2026.12.
    let out = run_hx(
        tmp.path(),
        &[
            "cbb",
            "resolve",
            "--registry",
            &root_s,
            "--bom",
            "2026.12",
            "--require",
            "cbb-base@==2026.11",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("diamond conflict on cbb-base"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Expired override: red before solving.
    let tmp2 = TempDir::new().unwrap();
    let root2 = fake_registry(
        &tmp2,
        "\n  - cbb: cbb-base\n    reason: test\n    expires: \"2020-01-01\"\n    owner: test",
    );
    let out = run_hx(
        tmp2.path(),
        &[
            "cbb",
            "resolve",
            "--registry",
            &root2.to_string_lossy(),
            "--bom",
            "2026.12",
            "--today",
            "2026-12-29",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("override for cbb-base expired"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
