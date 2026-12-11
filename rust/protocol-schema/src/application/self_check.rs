use crate::adapters::loader::parse_schema_str;
use crate::application::codegen::generate_one;
use crate::domain::validate::validate_document;
use crate::ports::LoadedSchema;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfCheckResult {
    pub passed: usize,
    pub failures: Vec<String>,
}

impl SelfCheckResult {
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Positive + negative invariant self-check proving the compiler accepts valid HFP 3.0 schemas
/// and deterministically turns RED on every forbidden anti-pattern.
pub fn run_self_check() -> SelfCheckResult {
    let mut passed = 0usize;
    let mut failures = Vec::new();

    // 1. Positive: valid 698 SoA 10B schema
    let ok_698 = r#"
kind: protocol
name: selfcheck_698
prefix: sc698
protocol: dl698
schema_version: 1
objects:
  - key: 0x00100201
    kind: ENERGY
    wire_type: AXDR_U32
    perm: [R]
    sec_level: 1
    sub_id: 1
    arg_or_fn: 0
  - key: 0x00100200
    kind: ENERGY
    wire_type: AXDR_U32
    perm: [R]
    sec_level: 1
    sub_id: 0
    arg_or_fn: 0
"#;
    match parse_schema_str("selfcheck_698.yaml", ok_698) {
        Ok(doc) => {
            let diag = validate_document("selfcheck_698.yaml", &doc);
            if !diag.is_empty() {
                failures.push(format!("positive 698 failed validation: {diag}"));
            } else {
                let loaded = LoadedSchema {
                    source: "selfcheck_698.yaml".to_string(),
                    module: None,
                    document: doc,
                };
                match generate_one(&loaded) {
                    Ok(arts)
                        if arts.len() == 1
                            && arts[0].content.contains("sizeof(nd_obj_meta_t) == 6u")
                            && arts[0].content.contains("0x00100200u")
                            && arts[0].content.find("0x00100200u")
                                < arts[0].content.find("0x00100201u") =>
                    {
                        passed += 1;
                    }
                    Ok(_) => failures.push("positive 698 codegen missing SoA sort/assert".into()),
                    Err(e) => failures.push(format!("positive 698 codegen failed: {e}")),
                }
            }
        }
        Err(e) => failures.push(format!("positive 698 parse failed: {e}")),
    }

    // 2. Negative fixtures: each MUST fail with the exact rule_id
    let negatives: &[(&str, &str, &str)] = &[
        (
            "neg_packed.yaml",
            "PROTO_NO_PACKED_M0",
            "kind: protocol\nname: bad_packed\nprefix: bp\nprotocol: dl698\npacked: true\nobjects:\n  - key: 0x00100200\n    kind: ENERGY\n    wire_type: AXDR_U32\n    perm: [R]\n    sub_id: 0\n",
        ),
        (
            "neg_raw_ram.yaml",
            "PROTO_NO_RAW_RAM_ADDR",
            "kind: protocol\nname: bad_ram\nprefix: br\nprotocol: dl698\nobjects:\n  - key: 0x00100200\n    kind: ENERGY\n    wire_type: AXDR_U32\n    perm: [R]\n    sub_id: 0\n    ram_addr: 0x20001000\n",
        ),
        (
            "neg_dup_key.yaml",
            "PROTO_DUPLICATE_KEY",
            "kind: protocol\nname: bad_dup\nprefix: bd\nprotocol: dl645\nobjects:\n  - key: 0x00010000\n    kind: ENERGY\n    wire_type: BCD4\n    perm: [R]\n    sub_id: 0\n  - key: 0x00010000\n    kind: ENERGY\n    wire_type: BCD4\n    perm: [R]\n    sub_id: 1\n",
        ),
        (
            "neg_ipc_non_pow2.yaml",
            "IPC_RING_POW2",
            "kind: ipc_pod\nname: bad_ring\nc_type: bad_msg_t\nring_capacity: 12\nfields:\n  - name: seq\n    type: u32\n",
        ),
        (
            "neg_mod_abi_unbounded_ptr.yaml",
            "MOD_ABI_UNBOUNDED_BUF",
            "kind: mod_abi\nname: bad_abi\nmagic: 0x4E444142\nabi_major: 1\nabi_minor: 0\nmethods:\n  - slot: 0\n    name: read_raw\n    ret: i32\n    params:\n      - name: dst\n        type: mut_buf_ptr\n",
        ),
        (
            "neg_persist_max_bytes.yaml",
            "PERSIST_MAX_BYTES",
            "kind: persistence\nname: bad_delta\nc_type: bad_delta_t\nmagic: 0x42524E31\nversion: 1\nmax_bytes: 8\nfields:\n  - name: a\n    type: u64\n  - name: b\n    type: u32\n",
        ),
        (
            "neg_edge698_dup_oi.yaml",
            "EDGE698_DUP_OI",
            "kind: edge_698_registry\nname: bad_reg\nprefix: dcu_698\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: a\n    scope: PER_METER\n    tier: REQUIRED_REAL\n  - oi: 0x0010\n    class_id: 1\n    name: b\n    scope: PER_METER\n    tier: REQUIRED_REAL\n",
        ),
        (
            "neg_edge698_param_non_class8.yaml",
            "EDGE698_PARAM_CLASS8",
            "kind: edge_698_registry\nname: bad_param\nprefix: dcu_698\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: bad_p\n    scope: PER_METER\n    tier: REQUIRED_REAL\n    param_whitelist: true\n",
        ),
        (
            "neg_edge698_acl_contradiction.yaml",
            "EDGE698_ACL_CONTRADICTION",
            "kind: edge_698_registry\nname: bad_acl\nprefix: dcu_698\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: bad_a\n    scope: PER_METER\n    tier: REQUIRED_REAL\n    acl:\n      exclude: true\n      attrs:\n        - { id: 2, rights: R }\n",
        ),
        (
            "neg_edge698_bad_handler.yaml",
            "EDGE698_HANDLER_IDENT",
            "kind: edge_698_registry\nname: bad_fn\nprefix: dcu_698\nobjects:\n  - oi: 0x0010\n    class_id: 1\n    name: bad_f\n    scope: PER_METER\n    tier: REQUIRED_REAL\n    read_fn: \"0x20001000\"\n",
        ),
        (
            "neg_edge_pt_control_no_route.yaml",
            "EDGE_PT_CONTROL_ROUTE",
            "kind: edge_point_mapping\nname: bad_ctrl\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: breaker_trip\n    value_type: BOOL\n    access: CONTROL\n    address: { unit_id: 1, fc: 5, addr: 1, reg_type: COIL, count: 1 }\n",
        ),
        (
            "neg_edge_pt_nan_scale.yaml",
            "EDGE_PT_FINITE_FLOAT",
            "kind: edge_point_mapping\nname: bad_nan\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: p_kw\n    value_type: F64\n    access: RO\n    scale: .nan\n    address: { unit_id: 1, fc: 3, addr: 1, reg_type: I16, count: 1 }\n",
        ),
        (
            "neg_edge_pt_bad_fc.yaml",
            "EDGE_PT_ADDR",
            "kind: edge_point_mapping\nname: bad_fc\nprefix: mb\nprotocol: modbus\npoints:\n  - handle: 1\n    name: p_kw\n    value_type: F64\n    access: RO\n    address: { unit_id: 1, fc: 99, addr: 1, reg_type: I16, count: 1 }\n",
        ),
    ];

    // Additional positive checks for Edge698Registry and EdgePointMapping
    let ok_edge698 = r#"
kind: edge_698_registry
name: sc_edge698
prefix: sc_dcu
schema_version: 1
objects:
  - oi: 0x4000
    class_id: 8
    name: meter_clock
    scope: SINGLETON
    tier: REQUIRED_REAL
    attr_mask: [2, 3]
    param_whitelist: true
    acl:
      exclude: false
      attrs:
        - { id: 2, rights: RW }
      methods: []
  - oi: 0x0010
    class_id: 1
    name: fwd_energy
    scope: PER_METER
    tier: REQUIRED_REAL
    attr_mask: [2, 3, 4, 5]
    read_fn: dcu_698_var_read
    acl:
      exclude: false
      attrs:
        - { id: 2, rights: R }
        - { id: 3, rights: R }
      methods: []
"#;
    match parse_schema_str("selfcheck_edge698.yaml", ok_edge698) {
        Ok(doc) => {
            let diag = validate_document("selfcheck_edge698.yaml", &doc);
            if !diag.is_empty() {
                failures.push(format!("positive edge698 failed validation: {diag}"));
            } else {
                let loaded = LoadedSchema {
                    source: "selfcheck_edge698.yaml".to_string(),
                    module: None,
                    document: doc,
                };
                match generate_one(&loaded) {
                    // Expected A-XDR bytes: 2B header + (11 + 6*2) + (11 + 6*1) = 2 + 23 + 17 = 42
                    Ok(arts)
                        if arts.len() == 3
                            && arts[0]
                                .content
                                .contains("SC_DCU_ACL_ENCODED_BYTES          (42u)") =>
                    {
                        passed += 1;
                    }
                    Ok(arts) => failures.push(format!(
                        "positive edge698 codegen mismatch ({} arts)",
                        arts.len()
                    )),
                    Err(e) => failures.push(format!("positive edge698 codegen failed: {e}")),
                }
            }
        }
        Err(e) => failures.push(format!("positive edge698 parse failed: {e}")),
    }

    let ok_edge_pt = r#"
kind: edge_point_mapping
name: sc_edge_pt
prefix: sc_mb
protocol: modbus
schema_version: 1
points:
  - handle: 1001
    name: pcs_power
    value_type: F64
    access: CONTROL
    scale: 0.1
    offset: 0.0
    deadband: 0.05
    control_route: CMD_ACTION_CONTROL
    address: { unit_id: 1, fc: 3, addr: 40001, reg_type: I16, count: 1 }
"#;
    match parse_schema_str("selfcheck_edge_pt.yaml", ok_edge_pt) {
        Ok(doc) => {
            let diag = validate_document("selfcheck_edge_pt.yaml", &doc);
            if !diag.is_empty() {
                failures.push(format!("positive edge_point failed validation: {diag}"));
            } else {
                let loaded = LoadedSchema {
                    source: "selfcheck_edge_pt.yaml".to_string(),
                    module: None,
                    document: doc,
                };
                match generate_one(&loaded) {
                    Ok(arts)
                        if arts.len() == 1
                            && arts[0].content.contains("sc_mb_find_by_proto_key")
                            && arts[0].content.contains("sc_mb_find_by_handle") =>
                    {
                        passed += 1;
                    }
                    Ok(_) => failures.push("positive edge_point codegen missing helpers".into()),
                    Err(e) => failures.push(format!("positive edge_point codegen failed: {e}")),
                }
            }
        }
        Err(e) => failures.push(format!("positive edge_point parse failed: {e}")),
    }

    for &(src, expected_rule, body) in negatives {
        match parse_schema_str(src, body) {
            Ok(doc) => {
                let diag = validate_document(src, &doc);
                if diag.errors.iter().any(|e| e.rule_id == expected_rule) {
                    passed += 1;
                } else {
                    failures.push(format!(
                        "negative fixture `{src}` expected rule `{expected_rule}`, got: {diag}"
                    ));
                }
            }
            Err(e) if e.rule_id == expected_rule => {
                passed += 1;
            }
            Err(e) => failures.push(format!(
                "negative fixture `{src}` expected rule `{expected_rule}`, parse error: {e}"
            )),
        }
    }

    let (hfp_passed, hfp_failures) = crate::application::hfp_bundle::run_hfp_bundle_self_check();
    passed += hfp_passed;
    failures.extend(hfp_failures);

    SelfCheckResult { passed, failures }
}
