use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn west_bin() -> &'static str {
    env!("CARGO_BIN_EXE_west")
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("git failed to spawn");
    assert!(
        out.status.success(),
        "git {:?} in {} failed:\nstdout: {}\nstderr: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_git_repo(dir: &Path, files: &[(&str, &str)]) -> String {
    fs::create_dir_all(dir).expect("mkdir");
    run_git(dir, &["init", "-b", "main"]);
    for (rel, content) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("mkdir parent");
        }
        fs::write(&p, content).expect("write file");
    }
    run_git(dir, &["add", "."]);
    run_git(dir, &["commit", "-m", "initial commit"]);
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .expect("rev-parse");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn config_file(name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, "").ok();
    path.to_string_lossy().into_owned()
}

fn run_west(cwd: &Path, args: &[&str]) -> Output {
    Command::new(west_bin())
        .args(args)
        .current_dir(cwd)
        .env("WEST_CONFIG_GLOBAL", config_file("west-e2e-global.ini"))
        .env("WEST_CONFIG_SYSTEM", config_file("west-e2e-system.ini"))
        .env("NO_COLOR", "1")
        .output()
        .expect("west failed to spawn")
}

#[test]
fn full_git_workspace_lifecycle() {
    let tmp = TempDir::new().expect("tempdir");
    let remotes_dir = tmp.path().join("remotes");

    // 1. Create 3 real local git repos:
    //    - mod_leaf (imported transitively by mod_mid)
    //    - mod_mid (has its own west.yml that imports mod_leaf)
    //    - app_repo (top-level manifest repo)
    let leaf_dir = remotes_dir.join("mod_leaf");
    let leaf_sha = init_git_repo(
        &leaf_dir,
        &[("src/leaf.c", "const char *msg = \"HELLO_ZEPHYR_LEAF\";\n")],
    );

    let mid_dir = remotes_dir.join("mod_mid");
    let mid_manifest = format!(
        "manifest:\n  projects:\n    - name: mod_leaf\n      url: {}\n      revision: main\n      path: modules/leaf\n",
        leaf_dir.display()
    );
    let mid_sha = init_git_repo(
        &mid_dir,
        &[
            ("west.yml", &mid_manifest),
            ("src/mid.c", "const char *tag = \"HELLO_ZEPHYR_MID\";\n"),
        ],
    );

    let app_dir = remotes_dir.join("app_repo");
    let app_manifest = format!(
        "manifest:\n  version: \"1.2\"\n  self:\n    path: app\n  projects:\n    - name: mod_mid\n      url: {}\n      revision: main\n      path: modules/mid\n      import: true\n",
        mid_dir.display()
    );
    init_git_repo(&app_dir, &[("west.yml", &app_manifest)]);

    // 2. `west init -m <app_repo> --mr main ws`
    let ws = tmp.path().join("ws");
    let init_out = run_west(
        tmp.path(),
        &[
            "init",
            "-m",
            &app_dir.to_string_lossy(),
            "--mr",
            "main",
            &ws.to_string_lossy(),
        ],
    );
    assert!(
        init_out.status.success(),
        "west init failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    assert!(ws.join(".west/config").is_file());
    assert!(ws.join("app/west.yml").is_file());

    // 3. `west topdir` from nested dir
    let top_out = run_west(&ws.join("app"), &["topdir"]);
    assert!(top_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&top_out.stdout).trim(),
        ws.to_string_lossy().replace('\\', "/")
    );

    // 4. `west update` — clones mod_mid AND transitively imports & clones mod_leaf!
    let upd_out = run_west(&ws, &["update"]);
    assert!(
        upd_out.status.success(),
        "west update failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&upd_out.stdout),
        String::from_utf8_lossy(&upd_out.stderr)
    );
    assert!(ws.join("modules/mid/src/mid.c").is_file());
    assert!(ws.join("modules/leaf/src/leaf.c").is_file());

    // 5. `west list -f "{name}|{sha}|{cloned}"`
    let list_out = run_west(&ws, &["list", "-f", "{name}|{sha}|{cloned}"]);
    assert!(list_out.status.success());
    let list_txt = String::from_utf8_lossy(&list_out.stdout);
    assert!(list_txt.contains(&format!("mod_mid|{mid_sha}|cloned")));
    assert!(list_txt.contains(&format!("mod_leaf|{leaf_sha}|cloned")));

    // 6. `west manifest --freeze` contains exact frozen SHAs for both repos
    let freeze_out = run_west(&ws, &["manifest", "--freeze"]);
    assert!(
        freeze_out.status.success(),
        "west manifest --freeze failed: {}",
        String::from_utf8_lossy(&freeze_out.stderr)
    );
    let freeze_txt = String::from_utf8_lossy(&freeze_out.stdout);
    assert!(freeze_txt.contains(&mid_sha));
    assert!(freeze_txt.contains(&leaf_sha));

    // 7. `west diff` on clean workspace
    let diff_clean = run_west(&ws, &["diff"]);
    assert!(diff_clean.status.success());
    assert!(String::from_utf8_lossy(&diff_clean.stdout).contains("Empty diff in 3 projects."));

    // 8. Modify a file in mod_leaf -> `west status`, `west diff`, `west compare` detect it
    fs::write(
        ws.join("modules/leaf/src/leaf.c"),
        "const char *msg = \"MODIFIED_ZEPHYR_LEAF\";\n",
    )
    .expect("modify leaf");
    let diff_dirty = run_west(&ws, &["diff", "mod_leaf"]);
    assert!(diff_dirty.status.success());
    assert!(String::from_utf8_lossy(&diff_dirty.stdout).contains("MODIFIED_ZEPHYR_LEAF"));

    let status_out = run_west(&ws, &["status", "mod_leaf"]);
    assert!(status_out.status.success());
    assert!(String::from_utf8_lossy(&status_out.stdout).contains("leaf.c"));

    let cmp_out = run_west(&ws, &["compare", "mod_leaf"]);
    assert!(cmp_out.status.success());
    assert!(String::from_utf8_lossy(&cmp_out.stdout).contains("leaf.c"));

    // 9. `west forall -c "echo $WEST_PROJECT_NAME:$WEST_PROJECT_PATH"`
    let forall_cmd = if cfg!(windows) {
        "echo %WEST_PROJECT_NAME%:%WEST_PROJECT_PATH%"
    } else {
        "echo $WEST_PROJECT_NAME:$WEST_PROJECT_PATH"
    };
    let forall_out = run_west(&ws, &["forall", "-c", forall_cmd]);
    assert!(forall_out.status.success());
    let fa_txt = String::from_utf8_lossy(&forall_out.stdout);
    assert!(fa_txt.contains("mod_mid:modules/mid"));
    assert!(fa_txt.contains("mod_leaf:modules/leaf"));

    // 10. `west grep HELLO_ZEPHYR_MID`
    let grep_out = run_west(&ws, &["grep", "HELLO_ZEPHYR_MID"]);
    assert!(grep_out.status.success());
    assert!(String::from_utf8_lossy(&grep_out.stdout).contains("HELLO_ZEPHYR_MID"));

    // 11. `west config` set / get / append / alias / delete
    assert!(
        run_west(&ws, &["config", "custom.flag", "alpha"])
            .status
            .success()
    );
    assert!(
        run_west(&ws, &["config", "-a", "custom.flag", ",beta"])
            .status
            .success()
    );
    let cfg_get = run_west(&ws, &["config", "custom.flag"]);
    assert_eq!(
        String::from_utf8_lossy(&cfg_get.stdout).trim(),
        "alpha,beta"
    );
    assert!(
        run_west(&ws, &["config", "-d", "custom.flag"])
            .status
            .success()
    );
    assert!(!run_west(&ws, &["config", "custom.flag"]).status.success());
}
