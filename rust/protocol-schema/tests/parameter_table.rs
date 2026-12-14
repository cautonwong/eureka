use std::fs;
use std::process::Command;

use protocol_schema::adapters::loader::{FsSchemaReader, parse_schema_str};
use protocol_schema::application::codegen::{generate_all, generate_all_grouped};
use protocol_schema::application::multi_root::{ModuleRoot, load};
use protocol_schema::application::parameter_table::compose_parameter_tables;
use protocol_schema::domain::document::SchemaDocument;
use protocol_schema::domain::parameter_table::{
    ParameterLayout, ParameterRole, ParameterTableSchema,
};
use protocol_schema::domain::validate::validate_document;
use protocol_schema::ports::{LoadedSchema, SchemaReader};

fn loaded(source: &str, module: &str, yaml: &str) -> LoadedSchema {
    let document = parse_schema_str(source, yaml).expect("parse parameter_table");
    LoadedSchema {
        source: source.to_string(),
        module: Some(module.to_string()),
        document,
    }
}

fn table_of(schema: &LoadedSchema) -> &ParameterTableSchema {
    match &schema.document {
        SchemaDocument::ParameterTable(table) => table,
        other => panic!("expected parameter_table, got {}", other.kind_label()),
    }
}

fn generated_text(schemas: &[LoadedSchema]) -> String {
    let artifacts = generate_all(schemas).expect("generate parameter table");
    assert_eq!(artifacts.len(), 1, "profile and fragments emit one table");
    artifacts[0].content.clone()
}

/// Rows of a legacy four-field table, exactly as `check_param_tables.py`
/// splits them (`{ f0, f1, f2, f3 }`).
fn legacy_rows(text: &str, symbol: &str) -> Vec<Vec<String>> {
    let marker = format!("const parameter_item_t {symbol}[");
    let start = text.find(&marker).expect("legacy table present");
    let body_start = text[start..].find('{').unwrap() + start + 1;
    let body_end = text[body_start..]
        .find("\n};")
        .map(|offset| body_start + offset)
        .expect("legacy table body");
    text[body_start..body_end]
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let inner = line.strip_prefix('{')?.strip_suffix("},")?;
            Some(
                inner
                    .split(',')
                    .map(|field| field.trim().to_string())
                    .collect(),
            )
        })
        .collect()
}

fn range_rows(text: &str, prefix: &str) -> usize {
    let marker = format!("static const nd_param_range_t k_{prefix}_param_ranges[");
    let start = text.find(&marker).expect("range table present");
    let body_start = text[start..].find('{').unwrap() + start + 1;
    let body_end = text[body_start..]
        .find("\n};")
        .map(|offset| body_start + offset)
        .expect("range table body");
    text[body_start..body_end]
        .lines()
        .filter(|line| line.trim_start().starts_with("{ 0x"))
        .count()
}

const PROFILE: &str = r#"
kind: parameter_table
name: sg_params
prefix: sg
role: profile
legacy_symbol: parameter_item
capacity: 65536
init_direct:
  - { first: 0x0100, last: 0x01FF }
entries:
  - ids: { first: 0x0200, last: 0x02FF }
    addr: 0x200
    size: 2
    offset: 0x400
  - id: 0x0500
    addr: 0x300
    size: 1
    default: init_Password
  - ids: { first: 0x0000, last: 0x00FF }
    addr: 0x100
    size: 4
    offset: 0x800
    return_code: 7
    overridable: true
    default: init_Meter
    repeat: 2
"#;

#[test]
fn profile_generates_sorted_range_table_and_side_tables() {
    let schema = loaded("sg.yaml", "nd-profiles-stategrid", PROFILE);
    let diag = validate_document("sg.yaml", &schema.document);
    assert!(diag.is_empty(), "validation errors:\n{diag}");
    let table = table_of(&schema);
    assert_eq!(table.id_count(), 256 + 1 + 256);
    assert_eq!(table.entries.len(), 3);

    let text = generated_text(&[schema]);
    assert!(text.contains("ND_SG_PARAM_RANGE_COUNT  (3u)"), "{text}");
    assert!(text.contains("ND_SG_PARAM_ID_COUNT     (513u)"), "{text}");
    assert!(text.contains("nd_sg_param_check"), "{text}");
    assert!(text.contains("nd_sg_param_lookup"), "{text}");
    assert!(
        text.contains("static const nd_param_default_t k_sg_param_defaults[2]"),
        "{text}"
    );
    assert!(
        text.contains("static const nd_param_init_range_t k_sg_param_init_ranges[1]"),
        "{text}"
    );
    assert!(
        text.contains("extern const uint8_t init_Meter[];"),
        "{text}"
    );
    assert!(
        text.contains("extern const uint8_t init_Password[];"),
        "{text}"
    );

    let lower = text.find("ids 0x0000..0x00FF").expect("first range");
    let middle = text.find("ids 0x0200..0x02FF").expect("second range");
    let upper = text.find("ids 0x0500..0x0500").expect("third range");
    assert!(lower < middle && middle < upper, "ranges must be sorted");

    let rows = legacy_rows(&text, "parameter_item");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0], vec!["0x0000", "2", "4", "init_Meter"]);
    assert_eq!(rows[1], vec!["0x0200", "1", "2", "0"]);
    assert_eq!(rows[2], vec!["0x0500", "1", "1", "init_Password"]);

    // The generated header must compile and the lookup must return the tuple
    // the schema declares for an id in the middle of a range.
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("sg_params_param_table.h"), &text).unwrap();
    let harness = tmp.path().join("check.c");
    fs::write(
        &harness,
        r#"
#include "sg_params_param_table.h"

const uint8_t init_Meter[1024] = { 1u };
const uint8_t init_Password[8] = { 1u };

/* Independent oracle: walks the schema rows directly, never the generated table. */
static int expect(uint16_t id, nd_param_info_t *out) {
    if (id <= 0x00FFu) {
        out->return_code = 7;
        out->addr = 0x100u + (uint32_t)id * 4u;
        out->size = 4u;
        out->offset = 0x800u + (uint32_t)id * 4u;
        return 0;
    }
    if (id >= 0x0200u && id <= 0x02FFu) {
        uint32_t delta = (uint32_t)id - 0x0200u;
        out->return_code = 0;
        out->addr = 0x200u + delta * 2u;
        out->size = 2u;
        out->offset = 0x400u + delta * 2u;
        return 0;
    }
    if (id == 0x0500u) {
        out->return_code = 0;
        out->addr = 0x300u;
        out->size = 1u;
        out->offset = 0u;
        return 0;
    }
    out->return_code = -1;
    out->addr = 0u;
    out->size = 0u;
    out->offset = 0u;
    return -1;
}

int main(void) {
    nd_param_info_t info;
    nd_param_info_t want;
    uint32_t id;
    if (nd_sg_param_check() != 0) { return 1; }
    if (nd_sg_param_find(0x0050u) != 0) { return 2; }
    if (nd_sg_param_lookup(0x0050u, &info) != 0) { return 3; }
    if (info.return_code != 7) { return 4; }
    if (info.addr != 0x100u + 0x50u * 4u) { return 5; }
    if (info.size != 4u) { return 6; }
    if (info.offset != 0x800u + 0x50u * 4u) { return 7; }
    for (id = 0u; id <= 0xFFFFu; ++id) {
        int got = nd_sg_param_lookup((uint16_t)id, &info);
        int expected = expect((uint16_t)id, &want);
        if (got != expected) { return 8; }
        if (got == 0 && (info.return_code != want.return_code
                || info.addr != want.addr
                || info.size != want.size
                || info.offset != want.offset)) {
            return 9;
        }
    }
    if (nd_sg_param_lookup(0x0600u, &info) != -1) { return 10; }
    if (info.return_code != -1 || info.size != 0u) { return 11; }
    if (nd_sg_param_range(0x0600u) != NULL) { return 12; }
    return 0;
}
"#,
    )
    .unwrap();
    if Command::new("gcc").arg("--version").output().is_ok() {
        let exe = tmp.path().join("check");
        let out = Command::new("gcc")
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness)
            .arg("-o")
            .arg(&exe)
            .output()
            .expect("run gcc");
        assert!(
            out.status.success(),
            "host gcc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let run = Command::new(&exe).output().expect("run host check");
        assert!(run.status.success(), "lookup tuple mismatch");
    }
    if Command::new("arm-none-eabi-gcc")
        .arg("--version")
        .output()
        .is_ok()
    {
        let out = Command::new("arm-none-eabi-gcc")
            .args([
                "-mcpu=cortex-m0",
                "-mthumb",
                "-std=c11",
                "-Os",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pedantic",
                "-c",
            ])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness)
            .arg("-o")
            .arg(tmp.path().join("check_m0.o"))
            .output()
            .expect("run arm-none-eabi-gcc");
        assert!(
            out.status.success(),
            "Cortex-M0 compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

const BASE: &str = r#"
kind: parameter_table
name: sg_params
prefix: sg
role: profile
entries:
  - ids: { first: 0x0000, last: 0x00FF }
    addr: 0x100
    size: 4
    overridable: true
  - id: 0x0100
    addr: 0x200
    size: 1
"#;

const CUSTOMER_OVERRIDE: &str = r#"
kind: parameter_table
name: sg_params_customer
prefix: sg_customer
role: customer
merges_into: sg_params
merge: override
entries:
  - ids: { first: 0x0000, last: 0x00FF }
    addr: 0x99
    size: 8
  - id: 0x0200
    addr: 0x300
    size: 2
"#;

#[test]
fn customer_fragment_merges_exactly_once_with_declared_rule() {
    let base = loaded("sg.yaml", "nd-profiles-stategrid", BASE);
    let customer = loaded("customer.yaml", "customer-acme", CUSTOMER_OVERRIDE);
    let schemas = vec![base, customer];

    let composed = compose_parameter_tables(&schemas).unwrap();
    assert_eq!(composed.len(), 1);
    let merged = composed.values().next().unwrap();
    assert_eq!(merged.table.id_count(), 256 + 1 + 1);
    assert_eq!(
        merged.sources,
        vec![
            "nd-profiles-stategrid:sg.yaml".to_string(),
            "customer-acme:customer.yaml".to_string()
        ]
    );

    let groups = generate_all_grouped(&schemas).unwrap();
    let profile_group = groups
        .iter()
        .find(|group| group.module.as_deref() == Some("nd-profiles-stategrid"))
        .unwrap();
    let customer_group = groups
        .iter()
        .find(|group| group.module.as_deref() == Some("customer-acme"))
        .unwrap();
    assert_eq!(profile_group.artifacts.len(), 1);
    assert!(customer_group.artifacts.is_empty());

    let text = &profile_group.artifacts[0].content;
    assert!(text.contains("{ 0x00000099u, 8u, 0x00000000u, 0, 0x0000u, 0x00FFu }"));
    assert!(text.contains("ids 0x0200..0x0200"));
    let lower = text.find("ids 0x0000..0x00FF").unwrap();
    let middle = text.find("ids 0x0100..0x0100").unwrap();
    let upper = text.find("ids 0x0200..0x0200").unwrap();
    assert!(lower < middle && middle < upper);

    // Add-only append succeeds when the fragment stays disjoint.
    let append_only = CUSTOMER_OVERRIDE
        .replace("merge: override", "merge: append")
        .replace(
            "  - ids: { first: 0x0000, last: 0x00FF }\n    addr: 0x99\n    size: 8\n",
            "",
        );
    let text = generated_text(&[
        loaded("sg.yaml", "nd-profiles-stategrid", BASE),
        loaded("customer.yaml", "customer-acme", &append_only),
    ]);
    assert!(text.contains("ids 0x0200..0x0200"));

    // append cannot silently replace an existing id: the declared rule fails.
    let err = generate_all(&[
        loaded("sg.yaml", "nd-profiles-stategrid", BASE),
        loaded(
            "customer.yaml",
            "customer-acme",
            &CUSTOMER_OVERRIDE.replace("merge: override", "merge: append"),
        ),
    ])
    .expect_err("append overlap must fail");
    assert_eq!(err.rule_id, "PARAM_MERGE_DUPLICATE");
    assert!(
        err.message.contains("nd-profiles-stategrid:sg.yaml"),
        "{err}"
    );
    assert!(err.message.contains("customer-acme:customer.yaml"), "{err}");
}

#[test]
fn duplicate_after_merge_names_both_fragment_sources() {
    let first = r#"
kind: parameter_table
name: first_fragment
prefix: first
role: customer
merges_into: sg_params
merge: append
entries:
  - { id: 0x0300, addr: 0x400, size: 1 }
"#;
    let second = r#"
kind: parameter_table
name: second_fragment
prefix: second
role: customer
merges_into: sg_params
merge: append
entries:
  - { id: 0x0300, addr: 0x500, size: 1 }
"#;
    let err = generate_all(&[
        loaded("sg.yaml", "nd-profiles-stategrid", BASE),
        loaded("first.yaml", "customer-one", first),
        loaded("second.yaml", "customer-two", second),
    ])
    .expect_err("two fragments adding the same id must fail after merge");
    assert_eq!(err.rule_id, "PARAM_MERGE_DUPLICATE");
    assert!(err.message.contains("customer-one:first.yaml"), "{err}");
    assert!(err.message.contains("customer-two:second.yaml"), "{err}");
}

#[test]
fn duplicate_and_overlapping_ids_are_rejected() {
    let duplicate = r#"
kind: parameter_table
name: dup
prefix: dup
entries:
  - { id: 0x0010, addr: 0x100, size: 1 }
  - { id: 0x0010, addr: 0x200, size: 1 }
"#;
    let diag = validate_document(
        "dup.yaml",
        &parse_schema_str("dup.yaml", duplicate).unwrap(),
    );
    assert!(
        diag.errors
            .iter()
            .any(|e| e.rule_id == "PARAM_DUPLICATE_ID"),
        "{diag}"
    );

    let overlap = r#"
kind: parameter_table
name: overlap
prefix: ov
entries:
  - { ids: { first: 0x0000, last: 0x00FF }, addr: 0x100, size: 1 }
  - { ids: { first: 0x0080, last: 0x00FF }, addr: 0x200, size: 1 }
"#;
    let diag = validate_document(
        "overlap.yaml",
        &parse_schema_str("overlap.yaml", overlap).unwrap(),
    );
    assert!(
        diag.errors.iter().any(|e| e.rule_id == "PARAM_ID_OVERLAP"),
        "{diag}"
    );

    let capped = r#"
kind: parameter_table
name: capped
prefix: cap
capacity: 100
entries:
  - { ids: { first: 0x0000, last: 0x00FF }, addr: 0x100, size: 1 }
"#;
    let diag = validate_document(
        "capped.yaml",
        &parse_schema_str("capped.yaml", capped).unwrap(),
    );
    assert!(
        diag.errors.iter().any(|e| e.rule_id == "PARAM_CAPACITY"),
        "{diag}"
    );

    let init_overlap = r#"
kind: parameter_table
name: init_overlap
prefix: ini
init_direct:
  - { first: 0x0000, last: 0x00FF }
  - { first: 0x0080, last: 0x00FF }
entries:
  - { id: 0x0100, addr: 0x100, size: 1 }
"#;
    let diag = validate_document(
        "init.yaml",
        &parse_schema_str("init.yaml", init_overlap).unwrap(),
    );
    assert!(
        diag.errors
            .iter()
            .any(|e| e.rule_id == "PARAM_INIT_OVERLAP"),
        "{diag}"
    );
}

#[test]
fn full_id_domain_stays_far_below_a_materialized_table() {
    let full = r#"
kind: parameter_table
name: full_domain
prefix: full
entries:
  - { ids: { first: 0x0000, last: 0xFFFF }, addr: 0x00100000, size: 1, offset: 0 }
"#;
    let schema = loaded("full.yaml", "nd-profiles-stategrid", full);
    let table = table_of(&schema);
    assert_eq!(table.id_count(), 65_536);
    let text = generated_text(&[schema]);
    assert_eq!(range_rows(&text, "full"), 1);
    assert_eq!(legacy_rows(&text, "parameter_item").len(), 1);
    assert!(
        text.len() < 16 * 1024,
        "one-range 65,536-id table must stay tiny, got {} B",
        text.len()
    );
    let materialized = 65_536usize * 12;
    assert!(
        text.len() * 10 < materialized,
        "generated {} B must be an order of magnitude below {} B",
        text.len(),
        materialized
    );
    assert!(
        text.contains("ND_FULL_PARAM_ID_COUNT     (65536u)"),
        "{text}"
    );
}

#[test]
fn generation_is_deterministic_across_runs_and_root_order() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("first");
    let second = tmp.path().join("second");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(
        first.join("profile.yaml"),
        BASE.replace("sg_params", "ordered_profile"),
    )
    .unwrap();
    fs::write(
        second.join("customer.yaml"),
        CUSTOMER_OVERRIDE.replace("sg_params", "ordered_profile"),
    )
    .unwrap();

    let forward = FsSchemaReader::new(vec![first.clone(), second.clone()])
        .load_schemas()
        .unwrap();
    let reverse = FsSchemaReader::new(vec![second, first])
        .load_schemas()
        .unwrap();
    let a = generate_all(&forward).unwrap();
    let b = generate_all(&reverse).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, generate_all(&forward).unwrap());

    let roots = vec![
        ModuleRoot {
            name: "nd-profiles-stategrid".to_string(),
            path: tmp.path().join("first"),
        },
        ModuleRoot {
            name: "customer-acme".to_string(),
            path: tmp.path().join("second"),
        },
    ];
    let mut reversed_roots = roots.clone();
    reversed_roots.reverse();
    let c = generate_all(&load(&roots).unwrap()).unwrap();
    let d = generate_all(&load(&reversed_roots).unwrap()).unwrap();
    assert_eq!(c, d);
}

#[test]
fn customer_cannot_change_an_immutable_base_entry() {
    let immutable = BASE.replace("    overridable: true\n", "");
    let err = generate_all(&[
        loaded("sg.yaml", "nd-profiles-stategrid", &immutable),
        loaded("customer.yaml", "customer-acme", CUSTOMER_OVERRIDE),
    ])
    .expect_err("immutable base entry must reject override");
    assert_eq!(err.rule_id, "PARAM_BASE_IMMUTABLE");
    assert!(err.message.contains("customer-acme:customer.yaml"), "{err}");
    assert!(
        err.message.contains("nd-profiles-stategrid:sg.yaml"),
        "{err}"
    );
    assert!(err.message.contains("ids 0x0000..0x00FF"), "{err}");

    let err = generate_all(&[loaded("orphan.yaml", "customer-acme", CUSTOMER_OVERRIDE)])
        .expect_err("fragment without its profile must fail");
    assert_eq!(err.rule_id, "PARAM_FRAGMENT_BASE_MISSING");
}

#[test]
fn customer_fragment_alone_is_not_generated() {
    let customer = loaded("customer.yaml", "customer-acme", CUSTOMER_OVERRIDE);
    let err = protocol_schema::application::codegen::generate_one(&customer)
        .expect_err("fragment cannot be generated alone");
    assert_eq!(err.rule_id, "PARAM_FRAGMENT_UNMERGED");
    assert_eq!(
        table_of(&customer).role,
        ParameterRole::Customer,
        "fragment identity is explicit"
    );
}

#[test]
fn legacy_view_matches_check_param_tables_row_shape() {
    let schema = loaded("sg.yaml", "nd-profiles-stategrid", PROFILE);
    let text = generated_text(&[schema]);
    let rows = legacy_rows(&text, "parameter_item");
    assert_eq!(rows.len(), 3);
    for row in &rows {
        assert_eq!(row.len(), 4, "checker splits exactly four fields: {row:?}");
        assert!(
            row[0].starts_with("0x")
                && row[0].len() == 6
                && row[0][2..].chars().all(|c| c.is_ascii_hexdigit()),
            "index literal is a bare 16-bit hex value: {row:?}"
        );
        assert!(
            row[1].chars().all(|c| c.is_ascii_digit()),
            "repeat is a bare integer: {row:?}"
        );
        assert!(
            row[2].chars().all(|c| c.is_ascii_digit()),
            "length is a bare integer: {row:?}"
        );
        assert!(
            row[3] == "0" || row[3].starts_with("init_"),
            "data is 0 or an init_ symbol: {row:?}"
        );
    }
    assert!(text.contains("static inline int nd_sg_param_check(void)"));
}

const COMPACT_ONE: &str = r#"
kind: parameter_table
name: compact_params
prefix: cp
role: profile
layout: compact
entries:
  - ids: { first: 0x0100, last: 0x0103 }
    len: 2
    default: init_Compact
"#;

#[test]
fn compact_single_range_emits_one_row_and_exact_lookups() {
    let schema = loaded("compact.yaml", "nd-profiles-stategrid", COMPACT_ONE);
    assert_eq!(table_of(&schema).layout, ParameterLayout::Compact);
    let diag = validate_document("compact.yaml", &schema.document);
    assert!(diag.is_empty(), "validation errors:\n{diag}");

    let text = generated_text(&[schema]);
    assert!(
        text.contains(
            "_Static_assert(sizeof(nd_param_compact_t) == 6u, \"compact parameter row must be 6 bytes\")"
        ),
        "{text}"
    );
    assert!(
        text.contains("static const nd_param_compact_t k_cp_param_rows[1] = {"),
        "{text}"
    );
    assert!(text.contains("    { 0x0100u, 4u, 2u, 0u },"), "{text}");
    assert!(
        text.contains("#define ND_CP_PARAM_BLOCK_BYTES (10u)"),
        "{text}"
    );
    assert!(
        !text.contains("const parameter_item_t"),
        "the compact layout must not duplicate every row as a legacy view:\n{text}"
    );

    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("compact_params_param_table.h"), &text).unwrap();
    let harness = tmp.path().join("check.c");
    fs::write(
        &harness,
        r#"
#include "compact_params_param_table.h"

const uint8_t init_Compact[10] = { 1u };

int main(void) {
    nd_param_info_t info;
    uint16_t id;
    if (nd_cp_param_check() != 0) { return 1; }
    if (sizeof(nd_param_compact_t) != 6u) { return 2; }
    if (nd_cp_param_block_bytes() != 10u) { return 3; }
    for (id = 0x0100u; id <= 0x0103u; ++id) {
        if (nd_cp_param_lookup(id, &info) != 0) { return 4; }
        if (info.return_code != 1) { return 5; }
        if (info.addr != 0u) { return 6; }
        if (info.size != 10u) { return 7; }
        if (info.offset != (uint32_t)(id - 0x0100u) * 2u) { return 8; }
    }
    if (nd_cp_param_lookup(0x00FFu, &info) != -1) { return 9; }
    if (info.return_code != -1 || info.addr != 0u || info.size != 0u || info.offset != 0u) {
        return 10;
    }
    if (nd_cp_param_lookup(0x0104u, &info) != -1) { return 11; }
    if (info.return_code != -1) { return 12; }
    if (nd_cp_param_range(0x0104u) != NULL) { return 13; }
    return 0;
}
"#,
    )
    .unwrap();
    if Command::new("gcc").arg("--version").output().is_ok() {
        let exe = tmp.path().join("check");
        let out = Command::new("gcc")
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness)
            .arg("-o")
            .arg(&exe)
            .output()
            .expect("run gcc");
        assert!(
            out.status.success(),
            "host gcc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let run = Command::new(&exe).output().expect("run host check");
        assert!(run.status.success(), "compact lookup tuple mismatch");
    }
    if Command::new("arm-none-eabi-gcc")
        .arg("--version")
        .output()
        .is_ok()
    {
        let out = Command::new("arm-none-eabi-gcc")
            .args([
                "-mcpu=cortex-m0",
                "-mthumb",
                "-std=c11",
                "-Os",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pedantic",
                "-c",
            ])
            .arg("-I")
            .arg(tmp.path())
            .arg(&harness)
            .arg("-o")
            .arg(tmp.path().join("check_m0.o"))
            .output()
            .expect("run arm-none-eabi-gcc");
        assert!(
            out.status.success(),
            "Cortex-M0 compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

const COMPACT_THREE: &str = r#"
kind: parameter_table
name: compact_three
prefix: c3
role: profile
layout: compact
entries:
  - { ids: { first: 0x0000, last: 0x0000 }, len: 1 }
  - { ids: { first: 0x0010, last: 0x0012 }, len: 4 }
  - { ids: { first: 0x0020, last: 0x0020 }, len: 8 }
"#;

#[test]
fn compact_three_rows_get_prefix_addrs_and_block_bytes() {
    let schema = loaded("compact3.yaml", "nd-profiles-stategrid", COMPACT_THREE);
    let text = generated_text(&[schema]);
    assert!(
        text.contains("#define ND_C3_PARAM_BLOCK_BYTES (27u)"),
        "{text}"
    );
    assert!(text.contains("{ 0x0000u, 1u, 1u, 0u }"), "{text}");
    assert!(text.contains("{ 0x0010u, 3u, 4u, 3u }"), "{text}");
    assert!(text.contains("{ 0x0020u, 1u, 8u, 17u }"), "{text}");
    assert!(
        !text.contains("const parameter_item_t"),
        "compact rows are not duplicated as a legacy view:\n{text}"
    );
    assert!(
        text.contains("static inline uint32_t nd_c3_param_block_bytes(void)"),
        "{text}"
    );
}

const COMPACT_ORDER: &str = r#"
kind: parameter_table
name: compact_order
prefix: co
role: profile
layout: compact
entries:
  - { ids: { first: 0x0200, last: 0x0201 }, len: 2 }
  - { ids: { first: 0x0100, last: 0x0100 }, len: 4 }
"#;

#[test]
fn compact_rows_keep_declaration_order_not_id_order() {
    let schema = loaded("compact_order.yaml", "nd-profiles-stategrid", COMPACT_ORDER);
    let text = generated_text(&[schema]);
    // The hand-written table is not id-sorted and `addr` is its running sum, so
    // the compact rows stay in declaration order and the lookup cannot bisect.
    assert!(text.contains("{ 0x0200u, 2u, 2u, 0u }"), "{text}");
    assert!(text.contains("{ 0x0100u, 1u, 4u, 6u }"), "{text}");
    assert!(
        text.contains("for (i = 0u; i < ND_CO_PARAM_RANGE_COUNT; ++i)"),
        "compact lookup must scan in declaration order:\n{text}"
    );
    assert!(text.contains("static inline int nd_co_param_check(void)"), "{text}");
}

#[test]
fn compact_rejects_derived_fields_and_bad_layout() {
    let with_addr = r#"
kind: parameter_table
name: bad_compact
prefix: bc
layout: compact
entries:
  - { id: 0x0100, len: 1, addr: 0x100 }
"#;
    let err = parse_schema_str("bad.yaml", with_addr).expect_err("addr is derived");
    assert_eq!(err.rule_id, "PARAM_COMPACT_FIELD");

    let unknown_layout = r#"
kind: parameter_table
name: bad_layout
prefix: bl
layout: wide
entries:
  - { id: 0x0100, len: 1 }
"#;
    let err = parse_schema_str("layout.yaml", unknown_layout).expect_err("unknown layout");
    assert_eq!(err.rule_id, "PARAM_LAYOUT");

    let len_overflow = r#"
kind: parameter_table
name: bad_len
prefix: bd
layout: compact
entries:
  - { id: 0x0100, len: 0x100000000 }
"#;
    let err = parse_schema_str("len.yaml", len_overflow).expect_err("len overflows u32");
    assert_eq!(err.rule_id, "PARAM_COMPACT_LEN");
}

const COMPACT_OVERFLOW: &str = r#"
kind: parameter_table
name: compact_overflow
prefix: co
role: profile
layout: compact
entries:
  - { ids: { first: 0x0000, last: 0x7FFF }, len: 2 }
"#;

#[test]
fn compact_block_above_uint16_is_rejected() {
    let doc = parse_schema_str("overflow.yaml", COMPACT_OVERFLOW).unwrap();
    let diag = validate_document("overflow.yaml", &doc);
    assert!(
        diag.errors
            .iter()
            .any(|e| e.rule_id == "PARAM_COMPACT_OVERFLOW"),
        "{diag}"
    );

    let err = generate_all(&[loaded(
        "overflow.yaml",
        "nd-profiles-stategrid",
        COMPACT_OVERFLOW,
    )])
    .expect_err("composition must reject an over-block compact table");
    assert_eq!(err.rule_id, "PARAM_COMPACT_OVERFLOW");
}

const COMPACT_PAIR: &str = r#"
kind: parameter_table
name: compact_pair
prefix: cq
role: profile
layout: compact
init_direct:
  - { first: 0x0100, last: 0x0101 }
entries:
  - ids: { first: 0x0100, last: 0x0103 }
    len: 2
    default: init_Pair
  - ids: { first: 0x0200, last: 0x0201 }
    len: 2
    default: init_PairB
"#;

#[test]
fn compact_param_check_rejects_corrupt_rows() {
    let schema = loaded("compact_pair.yaml", "nd-profiles-stategrid", COMPACT_PAIR);
    let base = generated_text(&[schema]);
    if Command::new("gcc").arg("--version").output().is_err() {
        return;
    }
    let harness = r#"
#include "compact_pair_param_table.h"
const uint8_t init_Pair[16] = { 0u };
const uint8_t init_PairB[6] = { 0u };
int main(void) { return nd_cq_param_check() != 0; }
"#;
    let run = |text: &str, want_ok: bool| {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("compact_pair_param_table.h"), text).unwrap();
        let src = tmp.path().join("check.c");
        fs::write(&src, harness).unwrap();
        let exe = tmp.path().join("check");
        let out = Command::new("gcc")
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic"])
            .arg("-I")
            .arg(tmp.path())
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .output()
            .expect("run gcc");
        assert!(
            out.status.success(),
            "host gcc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let ran = Command::new(&exe).output().expect("run host check");
        assert_eq!(
            ran.status.success(),
            want_ok,
            "nd_cq_param_check verdict for mutation:\n{text}"
        );
    };
    run(&base, true);
    for (label, from, to) in [
        (
            "last row id wrap",
            "{ 0x0200u, 2u, 2u, 10u }",
            "{ 0xFFFFu, 2u, 2u, 10u }",
        ),
        (
            "addr outside the block",
            "{ 0x0200u, 2u, 2u, 10u }",
            "{ 0x0200u, 2u, 2u, 11u }",
        ),
        (
            "overlapping addr",
            "{ 0x0200u, 2u, 2u, 10u }",
            "{ 0x0200u, 2u, 2u, 9u }",
        ),
        ("null default data", "{ 0u, init_Pair },", "{ 0u, NULL },"),
        (
            "inverted init range",
            "{ 0x0100u, 0x0101u },",
            "{ 0x0101u, 0x0100u },",
        ),
    ] {
        let mutated = base.replacen(from, to, 1);
        assert_ne!(mutated, base, "mutation {label:?} did not apply");
        run(&mutated, false);
    }
}
