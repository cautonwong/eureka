use std::fs;
use std::path::{Path, PathBuf};

use protocol_schema::adapters::loader::{FsArtifactStore, FsSchemaReader};
use protocol_schema::application::codegen::{generate_all, generate_all_grouped};
use protocol_schema::application::hfp_bundle::{HfpBundlePaths, render_bundle_with_modules};
use protocol_schema::application::multi_root::{ModuleRoot, load};
use protocol_schema::application::schema_lock::{build_lock, read_lock, verify_lock, write_lock};
use protocol_schema::ports::{ArtifactStore, SchemaReader};
use protocol_schema::validate_all;

fn write(path: &Path, rel: &str, body: &str) {
    let full = path.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, body).unwrap();
}

fn protocol(name: &str, prefix: &str, key: &str) -> String {
    format!(
        "kind: protocol\nname: {name}\nprefix: {prefix}\nprotocol: dl698\nschema_version: 1\nobjects:\n  - key: {key}\n    kind: ENERGY\n    wire_type: AXDR_U32\n    perm: [R]\n    sub_id: 0\n"
    )
}

fn edge698(name: &str, prefix: &str) -> String {
    format!(
        "kind: edge_698_registry\nname: {name}\nprefix: {prefix}\nschema_version: 1\nobjects:\n  - oi: 0x4000\n    class_id: 8\n    name: meter_clock\n    scope: SINGLETON\n    tier: REQUIRED_REAL\n"
    )
}

fn core_root(base: &Path) -> ModuleRoot {
    let path = base.join("nd-core");
    fs::create_dir_all(&path).unwrap();
    write(
        &path,
        "core.yaml",
        &protocol("core_proto", "core", "0x00100200"),
    );
    ModuleRoot {
        name: "nd-core".to_string(),
        path,
    }
}

fn profile_root(base: &Path) -> ModuleRoot {
    let path = base.join("nd-profiles-stategrid");
    fs::create_dir_all(&path).unwrap();
    write(&path, "sg.yaml", &protocol("sg_proto", "sg", "0x00200300"));
    ModuleRoot {
        name: "nd-profiles-stategrid".to_string(),
        path,
    }
}

#[test]
fn multi_root_two_module_success() {
    let tmp = tempfile::tempdir().unwrap();
    let roots = vec![core_root(tmp.path()), profile_root(tmp.path())];

    let schemas = load(&roots).unwrap();
    assert_eq!(schemas.len(), 2);
    assert!(
        schemas
            .iter()
            .all(|s| s.module.as_deref() == Some("nd-core")
                || s.module.as_deref() == Some("nd-profiles-stategrid"))
    );

    let diag = validate_all(&schemas);
    assert!(diag.is_empty(), "validation errors:\n{diag}");

    let artifacts = generate_all(&schemas).unwrap();
    let paths: Vec<String> = artifacts
        .iter()
        .map(|a| a.relative_path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(paths, vec!["core_proto_schema.h", "sg_proto_schema.h"]);
}

#[test]
fn duplicate_name_rejection_names_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    write(&a, "s.yaml", &protocol("persistence", "pa", "0x00100200"));
    write(&b, "s.yaml", &protocol("persistence", "pb", "0x00200300"));
    let roots = vec![
        ModuleRoot {
            name: "nd-core".to_string(),
            path: a,
        },
        ModuleRoot {
            name: "nd-profiles-stategrid".to_string(),
            path: b,
        },
    ];

    let schemas = load(&roots).unwrap();
    let err = generate_all(&schemas).expect_err("duplicate unit name must fail");
    assert_eq!(err.rule_id, "MULTI_ROOT_DUPLICATE");
    assert!(
        err.message.contains("duplicate unit name `persistence`"),
        "{err}"
    );
    assert!(err.message.contains("nd-core"), "{err}");
    assert!(err.message.contains("nd-profiles-stategrid"), "{err}");
}

#[test]
fn duplicate_output_path_rejection_names_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    write(&a, "s.yaml", &edge698("first_registry", "dcu_698"));
    write(&b, "s.yaml", &edge698("second_registry", "dcu_698"));
    let roots = vec![
        ModuleRoot {
            name: "nd-core".to_string(),
            path: a,
        },
        ModuleRoot {
            name: "nd-profiles-stategrid".to_string(),
            path: b,
        },
    ];

    let schemas = load(&roots).unwrap();
    let err = generate_all(&schemas).expect_err("duplicate output path must fail");
    assert_eq!(err.rule_id, "MULTI_ROOT_DUPLICATE");
    assert!(
        err.message
            .contains("duplicate generated output path `dcu_698_counts_gen.h`"),
        "{err}"
    );
    assert!(err.message.contains("nd-core"), "{err}");
    assert!(err.message.contains("nd-profiles-stategrid"), "{err}");
}

#[test]
fn lock_write_and_verify_pass_then_input_and_output_drift_fail() {
    let tmp = tempfile::tempdir().unwrap();
    let roots = vec![core_root(tmp.path()), profile_root(tmp.path())];
    let out = tmp.path().join("out");

    let schemas = load(&roots).unwrap();
    let groups = generate_all_grouped(&schemas).unwrap();
    let store = FsArtifactStore::new(out.clone());
    for group in &groups {
        for artifact in &group.artifacts {
            store.write_artifact(artifact).unwrap();
        }
    }

    for group in &groups {
        let module = group.module.as_deref().unwrap();
        let root = roots.iter().find(|r| r.name == module).unwrap();
        let lock = build_lock(module, &root.path, &group.artifacts).unwrap();
        write_lock(&root.path, &lock).unwrap();
        assert!(root.path.join("schema.lock").is_file());
        let parsed = read_lock(&root.path).unwrap();
        assert!(parsed.inputs.iter().all(|entry| entry.module == module));
        assert!(parsed.outputs.iter().all(|entry| entry.module == module));
        let issues = verify_lock(module, &root.path, &group.artifacts, &out).unwrap();
        assert!(issues.is_empty(), "lock should be clean: {issues:?}");
    }

    // Input drift: edit a schema file, keep the lock and the generated outputs.
    write(
        &roots[0].path,
        "core.yaml",
        &protocol("core_proto", "core", "0x00100201"),
    );
    let core_group = groups
        .iter()
        .find(|g| g.module.as_deref() == Some("nd-core"))
        .unwrap();
    let issues = verify_lock("nd-core", &roots[0].path, &core_group.artifacts, &out).unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i.contains("stale schema input") && i.contains("nd-core")),
        "expected stale input: {issues:?}"
    );

    // Output drift: tamper the generated file on disk, keep the schema and lock.
    let generated = out.join("sg_proto_schema.h");
    let original = fs::read_to_string(&generated).unwrap();
    fs::write(&generated, format!("{original}\n/* drift */\n")).unwrap();
    let sg_group = groups
        .iter()
        .find(|g| g.module.as_deref() == Some("nd-profiles-stategrid"))
        .unwrap();
    let issues = verify_lock(
        "nd-profiles-stategrid",
        &roots[1].path,
        &sg_group.artifacts,
        &out,
    )
    .unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i.contains("differs from schema.lock") && i.contains("nd-profiles-stategrid")),
        "expected stale output file: {issues:?}"
    );
    fs::write(&generated, &original).unwrap();

    // Regenerated output drift: schema change that changes the artifact digest.
    let reloaded = load(&roots).unwrap();
    let regrouped = generate_all_grouped(&reloaded).unwrap();
    let core_group = regrouped
        .iter()
        .find(|g| g.module.as_deref() == Some("nd-core"))
        .unwrap();
    let issues = verify_lock("nd-core", &roots[0].path, &core_group.artifacts, &out).unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i.contains("stale generated output") && i.contains("nd-core")),
        "expected stale regenerated output: {issues:?}"
    );
}

#[test]
fn single_root_module_mode_is_byte_equal_to_legacy_reader() {
    let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let legacy = FsSchemaReader::new(vec![examples.clone()])
        .load_schemas()
        .unwrap();
    let legacy_artifacts = generate_all(&legacy).unwrap();

    let roots = vec![ModuleRoot {
        name: "nd-examples".to_string(),
        path: examples,
    }];
    let module_artifacts = generate_all(&load(&roots).unwrap()).unwrap();

    assert_eq!(legacy_artifacts, module_artifacts);
}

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

const SG645: &str = r#"version: 1
protocol: dl645
entries:
  - di: 67109121
    format: FORMAT_01
    info: CommData_WR + CommData_RAM + 4
    address: '0xFFFF'
"#;

const PERSIST: &str = r#"version: 1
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
"#;

const IDIS: &str = r#"version: 1
protocol: dlms_obis
objects:
  - name: ND_OBIS_ACTIVE_ENERGY_IMPORT
    obis: [1, 0, 1, 8, 0, 255]
"#;

fn bundle_paths() -> HfpBundlePaths {
    HfpBundlePaths {
        object_gen: PathBuf::from("obj"),
        idis_gen: PathBuf::from("idis"),
    }
}

#[test]
fn hfp_bundle_consumes_multi_root_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let core = tmp.path().join("nd-proto-dl698");
    let profile = tmp.path().join("nd-profiles-stategrid");
    write(&core, "stategrid_698.yaml", SG698);
    write(&core, "persistence.yaml", PERSIST);
    write(&profile, "stategrid_645.yaml", SG645);
    write(&profile, "idis_obis.yaml", IDIS);

    let roots = vec![
        ("nd-proto-dl698".to_string(), core),
        ("nd-profiles-stategrid".to_string(), profile),
    ];
    let bundle = render_bundle_with_modules(&roots, &bundle_paths()).unwrap();
    assert_eq!(bundle.artifacts.len(), 7);
    assert!(
        bundle
            .artifacts
            .iter()
            .any(|a| a.relative_path.to_string_lossy() == "obj/nd_obj_dispatch.c")
    );

    // The same complete file in two modules overlaps every key, which is an
    // error naming both; a genuine split provides disjoint keys.
    let duplicate = tmp.path().join("duplicate");
    write(&duplicate, "stategrid_698.yaml", SG698);
    let mut conflicting = roots;
    conflicting.push(("nd-profiles-idis".to_string(), duplicate));
    let err = match render_bundle_with_modules(&conflicting, &bundle_paths()) {
        Ok(_) => panic!("overlapping bundle fragments must fail"),
        Err(err) => err,
    };
    assert_eq!(err.rule_id, "HFP_MODULE_KEY_DUPLICATE");
    assert!(err.message.contains("stategrid_698"), "{err}");
    assert!(err.message.contains("nd-proto-dl698"), "{err}");
    assert!(err.message.contains("nd-profiles-idis"), "{err}");
}
