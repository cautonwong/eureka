use std::path::PathBuf;
use std::process::Command;

use protocol_schema::adapters::loader::{FsArtifactStore, FsSchemaReader, parse_schema_str};
use protocol_schema::application::codegen::generate_all;
use protocol_schema::application::inspect::{format_inspection_text, inspect_schemas};
use protocol_schema::application::verify::{VerifyIssueKind, verify_artifacts};
use protocol_schema::domain::document::SchemaDocument;
use protocol_schema::domain::edge_698::{
    AclAttr, AclRights, Edge698Acl, Edge698Object, Edge698RegistrySchema, Edge698Scope,
    Edge698Tier, axdr_length_field_bytes,
};
use protocol_schema::domain::validate::validate_document;
use protocol_schema::ports::{ArtifactStore, SchemaReader};
use protocol_schema::validate_all;

fn edge_examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples-edge")
}

#[test]
fn edge_examples_validate_codegen_verify_and_compile_c11_strict() {
    let reader = FsSchemaReader::new(vec![edge_examples_dir()]);
    let schemas = reader.load_schemas().expect("load edge examples");
    assert_eq!(schemas.len(), 5);

    let diag = validate_all(&schemas);
    assert!(diag.is_empty(), "validation errors:\n{diag}");

    // Verify exact DCU 698 counts and A-XDR byte length formula against dcu_698_appconn.c:
    // 4 included ACL objects (0x0010, 0x0020, 0x4000, 0x8000):
    // - header: 1 (0x01) + 1 (M=4 < 128) = 2 B
    // - 0x0010: 4 attrs, 0 methods -> 11 + 6*4 = 35 B
    // - 0x0020: 4 attrs, 0 methods -> 11 + 6*4 = 35 B
    // - 0x4000: 3 attrs, 0 methods -> 11 + 6*3 = 29 B
    // - 0x8000: 3 attrs, 5 methods -> 11 + 6*8 = 59 B
    // Total = 2 + 35 + 35 + 29 + 59 = 160 B!
    // Deduplication: 0x0010 and 0x0020 share the exact same 4-attr list -> 3 unique attr lists, 1 method list.
    let reg = schemas
        .iter()
        .find_map(|s| match &s.document {
            SchemaDocument::Edge698Registry(r) => Some(r),
            _ => None,
        })
        .expect("dcu_698_registry present");
    let counts = reg.counts();
    assert_eq!(counts.object_rows, 5);
    assert_eq!(counts.acl_objects, 4);
    assert_eq!(counts.param_ois_count, 1);
    assert_eq!(counts.acl_encoded_bytes, 160);
    assert_eq!(counts.tier_required_real_count, 3);
    assert_eq!(counts.tier_hw_gated_count, 1);
    assert_eq!(counts.tier_not_applicable_count, 1);
    assert_eq!(counts.dedup_attr_tables, 3);
    assert_eq!(counts.dedup_method_tables, 1);

    // Inspection text + JSON
    let inspected = inspect_schemas(&schemas);
    let txt = format_inspection_text(&inspected);
    assert!(txt.contains("acl_axdr_bytes=160 B"));
    assert!(txt.contains("[edge_point_mapping/modbus]"));
    assert!(txt.contains("[edge_point_mapping/iec104]"));
    assert!(txt.contains("[edge_point_mapping/iec61850_mms]"));
    assert!(txt.contains("[edge_point_mapping/zc_topic]"));
    let json = serde_json::to_string_pretty(&inspected).expect("json");
    assert!(json.contains("\"acl_encoded_bytes\": 160"));

    // Generate all 7 headers (3 for Edge698Registry + 4 for EdgePointMapping)
    let artifacts = generate_all(&schemas).expect("codegen");
    assert_eq!(artifacts.len(), 7);

    let tmp = tempfile::tempdir().expect("tempdir");
    let store = FsArtifactStore::new(tmp.path().to_path_buf());
    for art in &artifacts {
        store.write_artifact(art).expect("write");
    }

    let rep = verify_artifacts(&artifacts, &store, true).expect("verify");
    assert!(rep.is_clean(), "verify issues: {:?}", rep.issues);

    // Tamper check
    let acl_path = tmp.path().join("dcu_698_acl_gen.h");
    let orig = std::fs::read_to_string(&acl_path).unwrap();
    std::fs::write(&acl_path, format!("{orig}\n/* tamper */\n")).unwrap();
    let drift = verify_artifacts(&artifacts, &store, true).expect("verify drift");
    assert_eq!(drift.issues[0].kind, VerifyIssueKind::ContentDrift);
    std::fs::write(&acl_path, &orig).unwrap();

    // Compile EVERY generated header with `gcc -std=c11 -Wall -Wextra -Werror -fsyntax-only`
    // AND compile + execute a live C11 binary proving runtime lookup + A-XDR byte count parity
    // with `dcu_698_appconn.c`!
    if Command::new("gcc").arg("--version").output().is_ok() {
        for art in &artifacts {
            let hdr = tmp.path().join(&art.relative_path);
            let out = Command::new("gcc")
                .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
                .arg("-I")
                .arg(tmp.path())
                .arg(&hdr)
                .output()
                .expect("gcc syntax check");
            assert!(
                out.status.success(),
                "gcc -fsyntax-only failed on {}:\n{}",
                hdr.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let harness = tmp.path().join("edge_runtime_test.c");
        std::fs::write(
            &harness,
            r#"
#include <stdio.h>
#include "dcu_698_counts_gen.h"
#include "dcu_698_objects_gen.h"
#include "dcu_698_acl_gen.h"
#include "iems_mb_mapping_gen.h"
#include "ftu_104_mapping_gen.h"
#include "dtu_mms_mapping_gen.h"
#include "robo_zc_mapping_gen.h"

/* Regression guard: public non-static dcu_698_object_at(size_t) MUST NOT collide with generated inline helpers */
extern const dcu_698_object_t *dcu_698_object_at(size_t index);

/* Stub handlers referenced by k_dcu_698_objects[] */
int dcu_698_var_read(const dcu_698_object_t *o, uint8_t a, uint8_t e, void *v) { (void)o;(void)a;(void)e;(void)v; return 0; }
int dcu_698_param_read(const dcu_698_object_t *o, uint8_t a, uint8_t e, void *v) { (void)o;(void)a;(void)e;(void)v; return 0; }
int dcu_698_param_write(const dcu_698_object_t *o, uint8_t a, uint8_t e, const void *v) { (void)o;(void)a;(void)e;(void)v; return 0; }
int dcu_698_ctrl_method(const dcu_698_object_t *o, uint8_t m, const void *p, void *r) { (void)o;(void)m;(void)p;(void)r; return 0; }
int dcu_698_axdr_read_energy(const dcu_698_object_t *o, uint32_t oad, uint8_t *b, size_t c, size_t *l) { (void)o;(void)oad;(void)b;(void)c;(void)l; return 0; }
int dcu_698_axdr_read_clock(const dcu_698_object_t *o, uint32_t oad, uint8_t *b, size_t c, size_t *l) { (void)o;(void)oad;(void)b;(void)c;(void)l; return 0; }
int dcu_698_axdr_write_clock(const dcu_698_object_t *o, uint32_t oad, const uint8_t *a, size_t l) { (void)o;(void)oad;(void)a;(void)l; return 0; }
int dcu_698_axdr_action_ctrl(const dcu_698_object_t *o, uint32_t omd, const uint8_t *a, size_t l) { (void)o;(void)omd;(void)a;(void)l; return 0; }

/* Exact copy of dcu_698_appconn.c byte counter to prove DCU_698_ACL_ENCODED_BYTES matches verbatim */
static size_t simulate_appconn_bytes(void) {
    size_t off = 1u; /* 0x01 array tag */
    size_t m = DCU_698_ACL_OBJECTS;
    if (m < 0x80u) {
        off += 1u;
    } else {
        size_t n = 0u, v = m;
        while (v > 0u) { v >>= 8u; n++; }
        off += 1u + n;
    }
    for (size_t i = 0u; i < m; i++) {
        const acl_object_t *obj = dcu_698_acl_object_at(i);
        off += 5u + 4u + (size_t)obj->n_attrs * 6u + 2u + (size_t)obj->n_methods * 6u;
    }
    return off;
}

int main(void) {
    if (simulate_appconn_bytes() != DCU_698_ACL_ENCODED_BYTES) return 1;
    if (dcu_698_find_index(0x0010u) != 0) return 2;
    if (dcu_698_find_index(0x8000u) != 4) return 3;
    if (dcu_698_find_index(0x9999u) != -1) return 4;
    const dcu_698_object_t *o0 = dcu_698_gen_object_at(0u);
    if (!o0 || o0->attr_mask[0] != 0x3Cu) return 5; /* bits 2,3,4,5 */
    if (dcu_698_gen_tier_at(3u) != DCU_TIER_NOT_APPLICABLE_DAR5) return 6;
    if (dcu_698_acl_find_index(0x4400u) != -1) return 7;
    if (dcu_698_acl_find_index(0x8000u) != 3) return 8;

    /* Forward + reverse point lookups across all 4 protocols */
    uint64_t mb_key = ((uint64_t)1u << 24u) | ((uint64_t)3u << 16u) | 40001u;
    const edge_point_map_entry_t *e1 = iems_mb_find_by_proto_key(mb_key);
    const edge_point_map_entry_t *e2 = iems_mb_find_by_handle(1001u);
    if (!e1 || e1 != e2 || e1->access != EDGE_ACCESS_CONTROL) return 9;

    const edge_point_map_entry_t *f1 = ftu_104_find_by_proto_key(16385u);
    const edge_point_map_entry_t *f2 = ftu_104_find_by_handle(2001u);
    if (!f1 || f1 != f2) return 10;

    const edge_point_map_entry_t *d1 = dtu_mms_find_by_handle(3002u);
    if (!d1 || dtu_mms_find_by_proto_key(d1->proto_key) != d1) return 11;

    const edge_point_map_entry_t *r1 = robo_zc_find_by_proto_key(102u);
    const edge_point_map_entry_t *r2 = robo_zc_find_by_handle(4002u);
    if (!r1 || r1 != r2) return 12;

    return 0;
}
"#,
        )
        .unwrap();

        let bin = tmp.path().join("edge_runtime_test");
        let cc = Command::new("gcc")
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness)
            .arg("-o")
            .arg(&bin)
            .output()
            .expect("gcc compile harness");
        assert!(
            cc.status.success(),
            "gcc compile harness failed:\n{}",
            String::from_utf8_lossy(&cc.stderr)
        );
        let run = Command::new(&bin).output().expect("run harness");
        assert!(
            run.status.success(),
            "runtime harness exited with {:?}",
            run.status.code()
        );
    }
}

#[test]
fn axdr_encoded_bytes_handles_long_length_encoding_over_128_objects() {
    assert_eq!(axdr_length_field_bytes(0), 1);
    assert_eq!(axdr_length_field_bytes(127), 1);
    assert_eq!(axdr_length_field_bytes(128), 2); // 0x81 0x80
    assert_eq!(axdr_length_field_bytes(255), 2); // 0x81 0xFF
    assert_eq!(axdr_length_field_bytes(256), 3); // 0x82 0x01 0x00

    let objects: Vec<Edge698Object> = (0u16..130u16)
        .map(|i| Edge698Object {
            oi: 0x1000 + i,
            class_id: 1,
            name: format!("obj_{i}"),
            scope: Edge698Scope::PerMeter,
            tier: Edge698Tier::RequiredReal,
            attr_mask: vec![2],
            method_mask: vec![],
            read_fn: None,
            write_fn: None,
            method_fn: None,
            read_axdr: None,
            write_axdr: None,
            action_axdr: None,
            param_whitelist: false,
            acl: Edge698Acl {
                exclude: false,
                attrs: vec![AclAttr {
                    id: 2,
                    rights: AclRights::R,
                }],
                methods: vec![],
            },
            doc: None,
        })
        .collect();
    let reg = Edge698RegistrySchema {
        name: "large_reg".to_string(),
        prefix: "dcu_698".to_string(),
        schema_version: 1,
        objects,
    };
    // M = 130 -> 1 (0x01) + 2 (0x81 0x82) + 130 * (11 + 6*1) = 3 + 2210 = 2213
    assert_eq!(reg.axdr_acl_encoded_bytes(), 2213);
}

#[test]
fn edge_negative_validation_rules_all_fail_closed() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "bad_class_id_0.yaml",
            "EDGE698_CLASS_ID",
            "kind: edge_698_registry\nname: r\nprefix: p\nobjects:\n  - oi: 0x0010\n    class_id: 0\n    name: x\n    scope: SHARED\n    tier: REQUIRED_REAL\n",
        ),
        (
            "bad_class_id_27.yaml",
            "EDGE698_CLASS_ID",
            "kind: edge_698_registry\nname: r\nprefix: p\nobjects:\n  - oi: 0x0010\n    class_id: 27\n    name: x\n    scope: SHARED\n    tier: REQUIRED_REAL\n",
        ),
        (
            "bad_scope.yaml",
            "EDGE698_SCOPE",
            "kind: edge_698_registry\nname: r\nprefix: p\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: x\n    scope: GLOBAL\n    tier: REQUIRED_REAL\n",
        ),
        (
            "bad_tier.yaml",
            "EDGE698_TIER",
            "kind: edge_698_registry\nname: r\nprefix: p\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: x\n    scope: SHARED\n    tier: FAKE_TIER\n",
        ),
        (
            "dup_attr_mask.yaml",
            "EDGE698_DUP_ATTR_MASK",
            "kind: edge_698_registry\nname: r\nprefix: p\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: x\n    scope: SHARED\n    tier: REQUIRED_REAL\n    attr_mask: [2, 2]\n",
        ),
        (
            "dup_handle.yaml",
            "EDGE_PT_DUP_HANDLE",
            "kind: edge_point_mapping\nname: m\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: a\n    value_type: F64\n    access: RO\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: U16, count: 1 }\n  - handle: 1\n    name: b\n    value_type: F64\n    access: RO\n    address: { unit_id: 1, fc: 3, addr: 2, reg_type: U16, count: 1 }\n",
        ),
        (
            "dup_proto_key.yaml",
            "EDGE_PT_DUP_PROTO_KEY",
            "kind: edge_point_mapping\nname: m\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: a\n    value_type: F64\n    access: RO\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: U16, count: 1 }\n  - handle: 2\n    name: b\n    value_type: F64\n    access: RO\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: U16, count: 1 }\n",
        ),
        (
            "bad_control_bypass.yaml",
            "EDGE_PT_CONTROL_ROUTE",
            "kind: edge_point_mapping\nname: m\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: a\n    value_type: BOOL\n    access: CONTROL\n    control_route: \"io/raw\"\n    address: { unit_id: 1, fc: 5, addr: 1, reg_type: COIL, count: 1 }\n",
        ),
        (
            "neg_deadband.yaml",
            "EDGE_PT_NEG_DEADBAND",
            "kind: edge_point_mapping\nname: m\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: a\n    value_type: F64\n    access: RO\n    deadband: -0.1\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: U16, count: 1 }\n",
        ),
        (
            "inf_offset.yaml",
            "EDGE_PT_FINITE_FLOAT",
            "kind: edge_point_mapping\nname: m\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: a\n    value_type: F64\n    access: RO\n    offset: .inf\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: U16, count: 1 }\n",
        ),
        (
            "iec104_ioa_overflow.yaml",
            "EDGE_PT_ADDR",
            "kind: edge_point_mapping\nname: m\nprefix: i104\nprotocol: iec104\npoints:\n  - handle: 1\n    name: a\n    value_type: F64\n    access: RO\n    address: { ioa: 0x01000000, asdu_type: 13, sbo: false }\n",
        ),
        (
            "raw_mem_addr.yaml",
            "EDGE_PT_NO_RAW_ADDR",
            "kind: edge_point_mapping\nname: m\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: a\n    value_type: F64\n    access: RO\n    ram_addr: 0x20001000\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: U16, count: 1 }\n",
        ),
    ];

    for &(src, expected_rule, body) in cases {
        match parse_schema_str(src, body) {
            Ok(doc) => {
                let diag = validate_document(src, &doc);
                assert!(
                    diag.errors.iter().any(|e| e.rule_id == expected_rule),
                    "case `{src}` expected rule `{expected_rule}`, got: {diag}"
                );
            }
            Err(e) => {
                assert_eq!(
                    e.rule_id, expected_rule,
                    "case `{src}` expected rule `{expected_rule}`, got parse error: {e}"
                );
            }
        }
    }
}
