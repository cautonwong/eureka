//! `hx modules cmake`: module closure errors, deterministic output, and a real
//! CMake include of the generated file.

use std::path::{Path, PathBuf};
use std::process::Command;

fn hx_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hx"))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("modules")
        .join(name)
}

fn run_hx(args: &[&str]) -> std::process::Output {
    let cfg = tempfile::tempdir().unwrap();
    let global = cfg.path().join("global.ini");
    let system = cfg.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();
    Command::new(hx_bin())
        .args(args)
        .env("WEST_CONFIG_GLOBAL", &global)
        .env("WEST_CONFIG_SYSTEM", &system)
        .output()
        .expect("spawn hx")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn generate(root: &Path, output: &Path) -> std::process::Output {
    run_hx(&[
        "modules",
        "cmake",
        "--root",
        root.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ])
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn three_level_chain_is_topological() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    copy_dir(&fixture("chain"), &root);
    let output = root.join("build/hx_modules.cmake");

    let out = generate(&root, &output);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let text = std::fs::read_to_string(&output).unwrap();
    let order = text
        .lines()
        .find(|line| line.starts_with("set(HX_MODULE_ORDER"))
        .expect("HX_MODULE_ORDER");
    assert_eq!(order, "set(HX_MODULE_ORDER \"c;b;a\")");

    let includes: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("include("))
        .collect();
    assert_eq!(includes.len(), 3, "{text}");
    assert_eq!(includes[0], "include(\"${HX_MODULE_C_DIR}/build.cmake\")");
    assert_eq!(includes[1], "include(\"${HX_MODULE_B_DIR}/build.cmake\")");
    assert_eq!(includes[2], "include(\"${HX_MODULE_A_DIR}/build.cmake\")");

    for (var, dir) in [
        ("HX_MODULE_C_DIR", "c"),
        ("HX_MODULE_B_DIR", "b"),
        ("HX_MODULE_A_DIR", "a"),
    ] {
        assert!(
            text.contains(&format!(
                "set({var} \"${{CMAKE_CURRENT_LIST_DIR}}/../modules/{dir}\")"
            )),
            "missing {var} in:\n{text}"
        );
    }
}

#[test]
fn generation_is_deterministic_and_relocatable() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let repo_a = first.path().join("repo");
    let repo_b = second.path().join("repo");
    copy_dir(&fixture("chain"), &repo_a);
    copy_dir(&fixture("chain"), &repo_b);

    let out_a = repo_a.join("build/hx_modules.cmake");
    let out_b = repo_b.join("build/hx_modules.cmake");
    assert!(generate(&repo_a, &out_a).status.success());
    assert!(generate(&repo_b, &out_b).status.success());

    let text_a = std::fs::read(&out_a).unwrap();
    let text_b = std::fs::read(&out_b).unwrap();
    assert_eq!(text_a, text_b);
    assert!(!String::from_utf8_lossy(&text_a).contains(repo_a.to_str().unwrap()));
    assert!(!String::from_utf8_lossy(&text_a).contains('\r'));
}

#[test]
fn missing_dependency_names_caller_and_target() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fixture("missing-dep");
    let output = tmp.path().join("hx_modules.cmake");

    let out = generate(&root, &output);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("module \"a\""), "stderr: {err}");
    assert!(err.contains("unknown module \"ghost\""), "stderr: {err}");
    assert!(err.contains("hfp-module.yml"), "stderr: {err}");
}

#[test]
fn cycle_reports_full_path() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("hx_modules.cmake");

    let out = generate(&fixture("cycle"), &output);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(
        err.contains("module dependency cycle: a -> b -> a"),
        "stderr: {err}"
    );
}

#[test]
fn unknown_field_names_file_and_key() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("hx_modules.cmake");

    let out = generate(&fixture("unknown-field"), &output);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("hfp-module.yml"), "stderr: {err}");
    assert!(err.contains("unknown key \"license\""), "stderr: {err}");
}

#[test]
fn standard_fields_are_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("hx_modules.cmake");

    let out = generate(&fixture("full"), &output);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let text = std::fs::read_to_string(&output).unwrap();
    assert!(
        text.contains("set(HX_MODULE_ORDER \"nd-third-party;nd-core\")"),
        "{text}"
    );
    assert!(text.contains("HX_MODULE_ND_CORE_DIR"), "{text}");
}

#[test]
fn check_detects_missing_and_stale_output() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    copy_dir(&fixture("chain"), &root);
    let output = root.join("build/hx_modules.cmake");

    let missing = run_hx(&[
        "modules",
        "cmake",
        "--root",
        root.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--check",
    ]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("generate it"),
        "{}",
        stderr(&missing)
    );

    assert!(generate(&root, &output).status.success());

    let clean = run_hx(&[
        "modules",
        "cmake",
        "--root",
        root.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--check",
    ]);
    assert!(clean.status.success(), "stderr: {}", stderr(&clean));
    assert!(String::from_utf8_lossy(&clean.stdout).contains("up to date"));

    std::fs::write(&output, "# tampered\n").unwrap();
    let stale = run_hx(&[
        "modules",
        "cmake",
        "--root",
        root.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--check",
    ]);
    assert!(!stale.status.success());
    assert!(stderr(&stale).contains("is stale"), "{}", stderr(&stale));
}

#[test]
fn cmake_includes_generated_file() {
    if Command::new("cmake").arg("--version").output().is_err() {
        eprintln!("skipping: cmake is not available");
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    copy_dir(&fixture("chain"), &root);
    let output = root.join("build/hx_modules.cmake");
    let generated = generate(&root, &output);
    assert!(generated.status.success(), "stderr: {}", stderr(&generated));

    let smoke = Command::new("cmake")
        .arg(format!("-DHX_MODULES_FILE={}", output.display()))
        .arg("-P")
        .arg(root.join("smoke.cmake"))
        .output()
        .expect("run cmake -P");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&smoke.stdout),
        String::from_utf8_lossy(&smoke.stderr)
    );
    assert!(smoke.status.success(), "cmake output: {combined}");
    assert!(
        combined.contains("hx_modules.cmake ok: c;b;a"),
        "{combined}"
    );
}

#[test]
fn modules_help_is_consistent() {
    let direct = run_hx(&["modules", "-h"]);
    assert!(direct.status.success());
    assert!(String::from_utf8_lossy(&direct.stdout).contains("usage: hx modules"));

    let via_help = run_hx(&["help", "modules"]);
    assert!(via_help.status.success());
    assert_eq!(direct.stdout, via_help.stdout);
}
