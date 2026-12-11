use std::path::PathBuf;
use std::process::Command;

fn hx_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hx"))
}

fn schema_examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("protocol-schema")
        .join("examples")
}

#[test]
fn hx_schema_cli_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global.ini");
    let system = dir.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();

    let run = |args: &[&str]| {
        Command::new(hx_bin())
            .args(args)
            .env("WEST_CONFIG_GLOBAL", &global)
            .env("WEST_CONFIG_SYSTEM", &system)
            .output()
            .expect("spawn hx")
    };

    // 1. Help works via both `hx schema -h` and `hx help schema`
    let h1 = run(&["schema", "-h"]);
    assert!(h1.status.success());
    assert!(String::from_utf8_lossy(&h1.stdout).contains("usage: hx schema"));

    let h2 = run(&["help", "schema"]);
    assert!(h2.status.success());
    assert_eq!(h1.stdout, h2.stdout);

    // 2. Built-in self-check passes
    let sc = run(&["schema", "self-check"]);
    assert!(
        sc.status.success(),
        "self-check stderr: {}",
        String::from_utf8_lossy(&sc.stderr)
    );
    assert!(String::from_utf8_lossy(&sc.stdout).contains("protocol-schema self-check ok"));

    let examples = schema_examples_dir();
    let ex_str = examples.to_string_lossy();
    let out_dir = dir.path().join("gen_out");
    let out_str = out_dir.to_string_lossy();

    // 3. Validate all 6 reference schemas
    let val = run(&["schema", "validate", &ex_str]);
    assert!(
        val.status.success(),
        "validate stderr: {}",
        String::from_utf8_lossy(&val.stderr)
    );
    assert!(String::from_utf8_lossy(&val.stdout).contains("6 schema file(s) validated"));

    // 4. Generate C11 headers
    let gen_out = run(&["schema", "gen", &ex_str, "-o", &out_str]);
    assert!(
        gen_out.status.success(),
        "gen stderr: {}",
        String::from_utf8_lossy(&gen_out.stderr)
    );
    assert!(out_dir.join("stategrid_698_schema.h").is_file());
    assert!(out_dir.join("brownout_delta_golden.h").is_file());
    assert!(out_dir.join("resident_v1_abi.h").is_file());

    // 5. Verify passes byte-for-byte
    let ver = run(&[
        "schema",
        "verify",
        &ex_str,
        "-o",
        &out_str,
        "--strict-stale",
    ]);
    assert!(
        ver.status.success(),
        "verify stderr: {}",
        String::from_utf8_lossy(&ver.stderr)
    );
    assert!(String::from_utf8_lossy(&ver.stdout).contains("7 artifact(s) match byte-for-byte"));

    // 6. Inspect emits valid JSON containing 10B SoA budget
    let ins = run(&["schema", "inspect", &ex_str, "--json"]);
    assert!(ins.status.success());
    let parsed: serde_json::Value =
        serde_json::from_slice(&ins.stdout).expect("valid inspect json");
    assert_eq!(parsed.as_array().unwrap().len(), 6);

    // 7. Tampering with a generated header causes verify to exit 1 with DRIFT
    let tampered = out_dir.join("stategrid_645_schema.h");
    std::fs::write(&tampered, "/* tampered */\n").unwrap();
    let ver_bad = run(&["schema", "verify", &ex_str, "-o", &out_str]);
    assert!(!ver_bad.status.success());
    assert!(String::from_utf8_lossy(&ver_bad.stderr).contains("DRIFT"));

    // 8. EdgeC Linux schema families (`edge_698_registry` + `edge_point_mapping`) end-to-end
    let edge_examples = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("protocol-schema")
        .join("examples-edge");
    let edge_ex_str = edge_examples.to_string_lossy();
    let edge_out = dir.path().join("edge_gen_out");
    let edge_out_str = edge_out.to_string_lossy();

    let edge_gen = run(&["schema", "gen", &edge_ex_str, "-o", &edge_out_str]);
    assert!(
        edge_gen.status.success(),
        "edge gen stderr: {}",
        String::from_utf8_lossy(&edge_gen.stderr)
    );
    assert!(edge_out.join("dcu_698_counts_gen.h").is_file());
    assert!(edge_out.join("dcu_698_objects_gen.h").is_file());
    assert!(edge_out.join("dcu_698_acl_gen.h").is_file());
    assert!(edge_out.join("iems_mb_mapping_gen.h").is_file());
    assert!(edge_out.join("ftu_104_mapping_gen.h").is_file());
    assert!(edge_out.join("dtu_mms_mapping_gen.h").is_file());
    assert!(edge_out.join("robo_zc_mapping_gen.h").is_file());

    let edge_ver = run(&[
        "schema",
        "verify",
        &edge_ex_str,
        "-o",
        &edge_out_str,
        "--strict-stale",
    ]);
    assert!(
        edge_ver.status.success(),
        "edge verify stderr: {}",
        String::from_utf8_lossy(&edge_ver.stderr)
    );

    let edge_ins = run(&["schema", "inspect", &edge_ex_str, "--json"]);
    assert!(edge_ins.status.success());
    let edge_json: serde_json::Value =
        serde_json::from_slice(&edge_ins.stdout).expect("valid edge inspect json");
    assert_eq!(edge_json.as_array().unwrap().len(), 5);
}

#[test]
fn hx_schema_hfp_bundle_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global.ini");
    let system = dir.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();

    let schemas = dir.path().join("schemas");
    let repo = dir.path().join("repo");
    let aux_dir = repo.join("targets/stategrid_meter/object/generated");
    std::fs::create_dir_all(&schemas).unwrap();
    std::fs::create_dir_all(&aux_dir).unwrap();

    std::fs::write(
        schemas.join("stategrid_698.yaml"),
        r#"version: 1
protocol: dl698
rate_index_max: 13
kinds: [ENERGY, DEMAND, VARIABLE, PARAM, EVENT, FREEZE, CONTROL, MONITOR]
srcs: [ACTIVE, RATE_INDEX]
formats:
  - { symbol: U32, type_tag: 6, shape: scalar, length: 4, array_len: 0 }
classes:
  - { access: GET, class: 0, default_dar: 6, attr_mask: 31 }
open_index: []
fallbacks:
  - { access: GET, class: 0, oi: 0, attr: 0, index: 0, kind: ENERGY, src_a: ACTIVE, src_b: 0, format: U32, dar: 6 }
rows:
  - { access: GET, class: 0, oi: 0, attr: 1, index: 0, kind: ENERGY, src_a: ACTIVE, src_b: 0, format: U32, dar: 6 }
capture_oads: [0x20000200]
record_ois: [0x5002]
freeze_keys:
  - { oi: 0x5002, kind: MINUTE, scheme: "0" }
"#,
    )
    .unwrap();
    std::fs::write(
        schemas.join("stategrid_645.yaml"),
        r#"version: 1
protocol: dl645
entries:
  - di: 67109121
    format: FORMAT_01
    info: CommData_WR + CommData_RAM + 4
    address: '0xFFFF'
"#,
    )
    .unwrap();
    std::fs::write(
        schemas.join("persistence.yaml"),
        r#"version: 1
blocks:
  - name: delta
    struct: nd_delta_t
    size: 8
    header: nd_delta.h
    versions: [0, 1]
    fields:
      - { name: magic, offset: 0, size: 4 }
      - { name: seq, offset: 4, size: 4 }
    golden: [1, 0, 0, 0, 2, 0, 0, 0]
    migrations:
      - { from: 0, to: 1, kind: identity }
"#,
    )
    .unwrap();
    std::fs::write(
        schemas.join("idis_obis.yaml"),
        r#"version: 1
protocol: dlms_obis
objects:
  - name: ND_OBIS_ACTIVE_ENERGY_IMPORT
    obis: [1, 0, 1, 8, 0, 255]
"#,
    )
    .unwrap();

    // Aux .inc files expected by verify
    std::fs::write(
        aux_dir.join("nd_obj_capture_oads.inc"),
        "static const uint32_t nd_obj_capture_oads[] = {\n    0x20000200u,\n};\n",
    )
    .unwrap();
    std::fs::write(
        aux_dir.join("nd_obj_record_table.inc"),
        "static const nd_obj_record_t nd_obj_records[] = {\n    { .oi = 0x5002, },\n};\n",
    )
    .unwrap();
    std::fs::write(
        aux_dir.join("nd_obj_freeze_keys.inc"),
        "    case 0x50020000u:\n",
    )
    .unwrap();

    let run = |args: &[&str]| {
        Command::new(hx_bin())
            .args(args)
            .env("WEST_CONFIG_GLOBAL", &global)
            .env("WEST_CONFIG_SYSTEM", &system)
            .output()
            .expect("spawn hx")
    };
    let s_str = schemas.to_string_lossy().into_owned();
    let r_str = repo.to_string_lossy().into_owned();

    let v = run(&["schema", "hfp-bundle", "validate", "--schemas", &s_str]);
    assert!(v.status.success(), "{}", String::from_utf8_lossy(&v.stderr));

    let g = run(&[
        "schema",
        "hfp-bundle",
        "gen",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
    ]);
    assert!(g.status.success(), "{}", String::from_utf8_lossy(&g.stderr));

    let chk = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
    ]);
    assert!(
        chk.status.success(),
        "{}",
        String::from_utf8_lossy(&chk.stderr)
    );

    // Tamper generated .c -> verify must fail
    std::fs::write(aux_dir.join("nd_obj_dispatch.c"), "/* tampered */\n").unwrap();
    let bad1 = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
    ]);
    assert!(!bad1.status.success());

    // Restore generated files, tamper aux .inc -> verify must fail
    let g2 = run(&[
        "schema",
        "hfp-bundle",
        "gen",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
    ]);
    assert!(g2.status.success());
    std::fs::write(
        aux_dir.join("nd_obj_freeze_keys.inc"),
        "    case 0x59990000u:\n",
    )
    .unwrap();
    let bad2 = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
    ]);
    assert!(!bad2.status.success());

    // Restore aux .inc, test --strict-stale rejects unexpected stray files
    std::fs::write(
        aux_dir.join("nd_obj_freeze_keys.inc"),
        "    case 0x50020000u:\n",
    )
    .unwrap();
    let clean_strict = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
        "--strict-stale",
    ]);
    assert!(
        clean_strict.status.success(),
        "{}",
        String::from_utf8_lossy(&clean_strict.stderr)
    );
    std::fs::write(aux_dir.join("stale_orphan.h"), "/* stale */\n").unwrap();
    let bad_stale = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &r_str,
        "--strict-stale",
    ]);
    assert!(!bad_stale.status.success());
    assert!(String::from_utf8_lossy(&bad_stale.stderr).contains("stale unexpected file"));
    std::fs::remove_file(aux_dir.join("stale_orphan.h")).unwrap();

    // Test explicit --object-gen / --idis-gen custom paths (e.g., W2-01a/W2-01b profile layout)
    let custom_repo = dir.path().join("custom_repo");
    let custom_obj = "components/profiles/stategrid_single/object/generated";
    let custom_idis = "components/profiles/idis_pack3/mapper_idis/generated";
    std::fs::create_dir_all(custom_repo.join(custom_obj)).unwrap();
    std::fs::create_dir_all(custom_repo.join(custom_idis)).unwrap();
    std::fs::write(
        custom_repo.join(custom_obj).join("nd_obj_capture_oads.inc"),
        "static const uint32_t nd_obj_capture_oads[] = {\n    0x20000200u,\n};\n",
    )
    .unwrap();
    std::fs::write(
        custom_repo.join(custom_obj).join("nd_obj_record_table.inc"),
        "static const nd_obj_record_t nd_obj_records[] = {\n    { .oi = 0x5002, },\n};\n",
    )
    .unwrap();
    std::fs::write(
        custom_repo.join(custom_obj).join("nd_obj_freeze_keys.inc"),
        "    case 0x50020000u:\n",
    )
    .unwrap();
    let cr_str = custom_repo.to_string_lossy().into_owned();
    let g_custom = run(&[
        "schema",
        "hfp-bundle",
        "gen",
        "--schemas",
        &s_str,
        "--root",
        &cr_str,
        "--object-gen",
        custom_obj,
        "--idis-gen",
        custom_idis,
    ]);
    assert!(
        g_custom.status.success(),
        "{}",
        String::from_utf8_lossy(&g_custom.stderr)
    );
    // Verify works both with explicit flags and with auto-detection on components/profiles/...
    let v_explicit = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &cr_str,
        "--object-gen",
        custom_obj,
        "--idis-gen",
        custom_idis,
        "--strict-stale",
    ]);
    assert!(
        v_explicit.status.success(),
        "{}",
        String::from_utf8_lossy(&v_explicit.stderr)
    );
    let v_auto = run(&[
        "schema",
        "hfp-bundle",
        "verify",
        "--schemas",
        &s_str,
        "--root",
        &cr_str,
        "--strict-stale",
    ]);
    assert!(
        v_auto.status.success(),
        "{}",
        String::from_utf8_lossy(&v_auto.stderr)
    );
}

#[test]
fn hx_schema_multi_root_lock_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global.ini");
    let system = dir.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();

    let run = |args: &[&str]| {
        Command::new(hx_bin())
            .args(args)
            .env("WEST_CONFIG_GLOBAL", &global)
            .env("WEST_CONFIG_SYSTEM", &system)
            .output()
            .expect("spawn hx")
    };

    let core = dir.path().join("nd-core");
    let profile = dir.path().join("nd-profiles-stategrid");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::create_dir_all(&profile).unwrap();
    let protocol = |name: &str, prefix: &str, key: &str| {
        format!(
            "kind: protocol\nname: {name}\nprefix: {prefix}\nprotocol: dl698\nschema_version: 1\nobjects:\n  - key: {key}\n    kind: ENERGY\n    wire_type: AXDR_U32\n    perm: [R]\n    sub_id: 0\n"
        )
    };
    std::fs::write(
        core.join("core.yaml"),
        protocol("core_proto", "core", "0x00100200"),
    )
    .unwrap();
    std::fs::write(
        profile.join("sg.yaml"),
        protocol("sg_proto", "sg", "0x00200300"),
    )
    .unwrap();

    let core_spec = format!("nd-core={}", core.display());
    let profile_spec = format!("nd-profiles-stategrid={}", profile.display());
    let out = dir.path().join("gen");
    let out_str = out.to_string_lossy().into_owned();

    let gen_out_res = run(&[
        "schema",
        "gen",
        "--module",
        &core_spec,
        "--module",
        &profile_spec,
        "-o",
        &out_str,
        "--write-lock",
    ]);
    assert!(
        gen_out_res.status.success(),
        "{}",
        String::from_utf8_lossy(&gen_out_res.stderr)
    );
    assert!(core.join("schema.lock").is_file());
    assert!(profile.join("schema.lock").is_file());
    assert!(out.join("core_proto_schema.h").is_file());
    assert!(out.join("sg_proto_schema.h").is_file());

    let verify = run(&[
        "schema",
        "verify",
        "--module",
        &core_spec,
        "--module",
        &profile_spec,
        "-o",
        &out_str,
        "--strict-stale",
    ]);
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let help = run(&["schema", "-h"]);
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("--module <module-name>=<schema-root-dir>"));
    assert!(help_text.contains("--write-lock"));

    // Change an input, regenerate outputs (without updating the lock), then verify.
    std::fs::write(
        core.join("core.yaml"),
        protocol("core_proto", "core", "0x00100201"),
    )
    .unwrap();
    let regen = run(&[
        "schema",
        "gen",
        "--module",
        &core_spec,
        "--module",
        &profile_spec,
        "-o",
        &out_str,
    ]);
    assert!(
        regen.status.success(),
        "{}",
        String::from_utf8_lossy(&regen.stderr)
    );
    let stale = run(&[
        "schema",
        "verify",
        "--module",
        &core_spec,
        "--module",
        &profile_spec,
        "-o",
        &out_str,
        "--strict-stale",
    ]);
    assert!(!stale.status.success());
    let stale_err = String::from_utf8_lossy(&stale.stderr);
    assert!(stale_err.contains("[LOCK]"), "{stale_err}");
    assert!(stale_err.contains("stale schema input"), "{stale_err}");
    assert!(stale_err.contains("nd-core"), "{stale_err}");
}

#[test]
fn hx_schema_multi_root_duplicate_name_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global.ini");
    let system = dir.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();

    let a = dir.path().join("a");
    let b = dir.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let body = "kind: protocol\nname: persistence\nprefix: p\nprotocol: dl698\nschema_version: 1\nobjects:\n  - key: 0x00100200\n    kind: ENERGY\n    wire_type: AXDR_U32\n    perm: [R]\n    sub_id: 0\n";
    std::fs::write(a.join("a.yaml"), body).unwrap();
    std::fs::write(b.join("b.yaml"), body).unwrap();

    let out = dir.path().join("gen");
    let output = Command::new(hx_bin())
        .args([
            "schema",
            "gen",
            "--module",
            &format!("nd-core={}", a.display()),
            "--module",
            &format!("nd-other={}", b.display()),
            "-o",
            &out.to_string_lossy(),
        ])
        .env("WEST_CONFIG_GLOBAL", &global)
        .env("WEST_CONFIG_SYSTEM", &system)
        .output()
        .expect("spawn hx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("MULTI_ROOT_DUPLICATE"), "{stderr}");
    assert!(stderr.contains("nd-core"), "{stderr}");
    assert!(stderr.contains("nd-other"), "{stderr}");
}

#[test]
fn hx_schema_hfp_bundle_multi_root_end_to_end() {
    const SG698: &str = r#"version: 1
protocol: dl698
rate_index_max: 13
kinds: [ENERGY, DEMAND, VARIABLE, PARAM, EVENT, FREEZE, CONTROL, MONITOR]
srcs: [ACTIVE, RATE_INDEX]
formats:
  - { symbol: U32, type_tag: 6, shape: scalar, length: 4, array_len: 0 }
classes:
  - { access: GET, class: 0, default_dar: 6, attr_mask: 31 }
open_index: []
fallbacks:
  - { access: GET, class: 0, oi: 0, attr: 0, index: 0, kind: ENERGY, src_a: ACTIVE, src_b: 0, format: U32, dar: 6 }
rows:
  - { access: GET, class: 0, oi: 0, attr: 1, index: 0, kind: ENERGY, src_a: ACTIVE, src_b: 0, format: U32, dar: 6 }
capture_oads: [0x20000200]
record_ois: [0x5002]
freeze_keys:
  - { oi: 0x5002, kind: MINUTE, scheme: "0" }
"#;
    const SG645: &str = "version: 1\nprotocol: dl645\nentries:\n  - di: 67109121\n    format: FORMAT_01\n    info: CommData_WR + CommData_RAM + 4\n    address: '0xFFFF'\n";
    const PERSIST: &str = "version: 1\nblocks:\n  - name: delta\n    struct: nd_delta_t\n    size: 8\n    header: nd_delta.h\n    versions: [0, 1]\n    fields:\n      - { name: magic, offset: 0, size: 4 }\n      - { name: seq, offset: 4, size: 4 }\n    golden: [1, 0, 0, 0, 2, 0, 0, 0]\n    migrations:\n      - { from: 0, to: 1, kind: identity }\n";
    const IDIS: &str = "version: 1\nprotocol: dlms_obis\nobjects:\n  - name: ND_OBIS_ACTIVE_ENERGY_IMPORT\n    obis: [1, 0, 1, 8, 0, 255]\n";

    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global.ini");
    let system = dir.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();
    let proto = dir.path().join("nd-proto-dl698");
    let profile = dir.path().join("nd-profiles-stategrid");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&proto).unwrap();
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::create_dir_all(repo.join("obj")).unwrap();
    std::fs::create_dir_all(repo.join("idis")).unwrap();
    std::fs::write(proto.join("stategrid_698.yaml"), SG698).unwrap();
    std::fs::write(proto.join("persistence.yaml"), PERSIST).unwrap();
    std::fs::write(profile.join("stategrid_645.yaml"), SG645).unwrap();
    std::fs::write(profile.join("idis_obis.yaml"), IDIS).unwrap();

    let output = Command::new(hx_bin())
        .args([
            "schema",
            "hfp-bundle",
            "gen",
            "--module",
            &format!("nd-proto-dl698={}", proto.display()),
            "--module",
            &format!("nd-profiles-stategrid={}", profile.display()),
            "--root",
            &repo.to_string_lossy(),
            "--object-gen",
            "obj",
            "--idis-gen",
            "idis",
        ])
        .env("WEST_CONFIG_GLOBAL", &global)
        .env("WEST_CONFIG_SYSTEM", &system)
        .output()
        .expect("spawn hx");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(repo.join("obj/nd_obj_dispatch.c").is_file());
    assert!(repo.join("idis/nd_idis_obis_table.h").is_file());
}
