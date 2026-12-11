use std::collections::{BTreeMap, BTreeSet};

use crate::domain::document::SchemaDocument;
use crate::domain::edge_698::Edge698RegistrySchema;
use crate::domain::edge_point::{EdgeAccess, EdgePointMappingSchema, PointAddress};
use crate::domain::error::SchemaDiagnostics;
use crate::domain::ipc::IpcPodSchema;
use crate::domain::mod_abi::{AbiParamType, ModAbiSchema};
use crate::domain::parameter_table::{
    IdRange, PARAM_ID_DOMAIN, ParameterLayout, ParameterMerge, ParameterRole, ParameterTableSchema,
};
use crate::domain::persistence::PersistenceSchema;
use crate::domain::protocol::{ObjKind, ProtocolSchema};
use crate::domain::types::{PodField, ScalarType, is_valid_c_ident, looks_like_raw_pointer};

/// Validate every domain invariant for a loaded schema document.
pub fn validate_document(source: &str, doc: &SchemaDocument) -> SchemaDiagnostics {
    let mut diag = SchemaDiagnostics::default();
    match doc {
        SchemaDocument::Protocol(p) => validate_protocol(source, p, &mut diag),
        SchemaDocument::Persistence(p) => validate_persistence(source, p, &mut diag),
        SchemaDocument::IpcPod(p) => validate_ipc(source, p, &mut diag),
        SchemaDocument::ModAbi(m) => validate_mod_abi(source, m, &mut diag),
        SchemaDocument::Edge698Registry(r) => validate_edge_698(source, r, &mut diag),
        SchemaDocument::EdgePointMapping(m) => validate_edge_point(source, m, &mut diag),
        SchemaDocument::ParameterTable(p) => validate_parameter_table(source, p, &mut diag),
    }
    diag
}

fn validate_protocol(source: &str, p: &ProtocolSchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&p.name) {
        diag.push(
            source,
            "PROTO_IDENT",
            format!("schema name `{}` is not a valid C11 identifier", p.name),
        );
    }
    if !is_valid_c_ident(&p.prefix) {
        diag.push(
            source,
            "PROTO_IDENT",
            format!("prefix `{}` is not a valid C11 identifier", p.prefix),
        );
    }
    if p.packed_requested {
        diag.push(
            source,
            "PROTO_NO_PACKED_M0",
            "packed layout is forbidden on Cortex-M0; use natural-aligned 4B+6B=10B SoA tables",
        );
    }
    if p.objects.is_empty() {
        diag.push(source, "PROTO_EMPTY", "protocol schema has zero objects");
        return;
    }

    let mut seen_keys: BTreeMap<u32, String> = BTreeMap::new();
    for (idx, obj) in p.objects.iter().enumerate() {
        if let Some(ref raw) = obj.forbidden_raw_addr {
            diag.push(
                source,
                "PROTO_NO_RAW_RAM_ADDR",
                format!(
                    "object[{idx}] ({}) contains forbidden raw RAM address / pointer `{raw}` (CommTab anti-pattern)",
                    obj.key_expr
                ),
            );
        }
        if let Some(prev) = seen_keys.insert(obj.key, obj.key_expr.clone()) {
            diag.push(
                source,
                "PROTO_DUPLICATE_KEY",
                format!(
                    "duplicate 32-bit key 0x{:08X} between `{prev}` and `{}`",
                    obj.key, obj.key_expr
                ),
            );
        }
        if obj.perm_sec.sec_level > 15 {
            diag.push(
                source,
                "PROTO_SEC_RANGE",
                format!(
                    "object `{}` sec_level {} exceeds 4-bit field max (15)",
                    obj.key_expr, obj.perm_sec.sec_level
                ),
            );
        }
        if !(obj.perm_sec.read || obj.perm_sec.write || obj.perm_sec.action) {
            diag.push(
                source,
                "PROTO_EMPTY_PERM",
                format!(
                    "object `{}` has no R/W/ACT permission bit set",
                    obj.key_expr
                ),
            );
        }
        if looks_like_raw_pointer(&obj.sub_id) || looks_like_raw_pointer(&obj.arg_or_fn) {
            diag.push(
                source,
                "PROTO_NO_RAW_RAM_ADDR",
                format!(
                    "object `{}` sub_id/arg_or_fn looks like a raw pointer",
                    obj.key_expr
                ),
            );
        }
        if let Ok(v) = parse_u64_expr(&obj.sub_id)
            && v > u64::from(u8::MAX)
        {
            diag.push(
                source,
                "PROTO_SUB_ID_RANGE",
                format!(
                    "object `{}` numeric sub_id {v} overflows uint8_t (0..=255)",
                    obj.key_expr
                ),
            );
        }
        if let Ok(v) = parse_u64_expr(&obj.arg_or_fn)
            && v > u64::from(u16::MAX)
        {
            diag.push(
                source,
                "PROTO_ARG_RANGE",
                format!(
                    "object `{}` numeric arg_or_fn {v} overflows uint16_t (0..=65535)",
                    obj.key_expr
                ),
            );
        }
        if obj.kind == ObjKind::Custom {
            match obj.custom_handler {
                None => diag.push(
                    source,
                    "PROTO_CUSTOM_HANDLER_REQUIRED",
                    format!(
                        "object `{}` has kind=CUSTOM but no `custom_handler` C function name",
                        obj.key_expr
                    ),
                ),
                Some(ref h) if !is_valid_c_ident(h) => diag.push(
                    source,
                    "PROTO_CUSTOM_HANDLER_IDENT",
                    format!(
                        "object `{}` custom_handler `{h}` is not a valid C11 identifier",
                        obj.key_expr
                    ),
                ),
                _ => {}
            }
        } else if obj.custom_handler.is_some() {
            diag.push(
                source,
                "PROTO_UNEXPECTED_CUSTOM_HANDLER",
                format!(
                    "object `{}` declares `custom_handler` but kind is {:?} (not CUSTOM)",
                    obj.key_expr, obj.kind
                ),
            );
        }
        if let Some(b) = obj.bounds
            && b.min > b.max
        {
            diag.push(
                source,
                "PROTO_BOUNDS_ORDER",
                format!(
                    "object `{}` has inverted bounds min ({}) > max ({})",
                    obj.key_expr, b.min, b.max
                ),
            );
        }
    }
}

fn validate_pod_fields(
    source: &str,
    rule_prefix: &'static str,
    fields: &[PodField],
    raw_pointer_fields: &[String],
    diag: &mut SchemaDiagnostics,
) {
    for bad in raw_pointer_fields {
        diag.push(
            source,
            rule_prefix,
            format!("forbidden raw pointer / non-POD field `{bad}`"),
        );
    }
    if fields.is_empty() {
        diag.push(source, rule_prefix, "struct must define at least one field");
        return;
    }
    let mut seen = BTreeSet::new();
    for f in fields {
        if !is_valid_c_ident(&f.name) {
            diag.push(
                source,
                rule_prefix,
                format!("field `{}` is not a valid C11 identifier", f.name),
            );
        }
        if !seen.insert(f.name.clone()) {
            diag.push(
                source,
                rule_prefix,
                format!("duplicate struct field `{}`", f.name),
            );
        }
        if f.count == 0 {
            diag.push(
                source,
                rule_prefix,
                format!("field `{}` array count must be >= 1", f.name),
            );
        }
    }
}

fn validate_persistence(source: &str, p: &PersistenceSchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&p.name) || !is_valid_c_ident(&p.c_type) {
        diag.push(
            source,
            "PERSIST_IDENT",
            format!(
                "persistence name `{}` / c_type `{}` must be valid C11 identifiers",
                p.name, p.c_type
            ),
        );
    }
    validate_pod_fields(
        source,
        "PERSIST_POD_FIELD",
        &p.fields,
        &p.raw_pointer_fields,
        diag,
    );

    let layout = p.layout();
    if let Some(max_b) = p.max_bytes
        && layout.size > max_b
    {
        diag.push(
            source,
            "PERSIST_MAX_BYTES",
            format!(
                "computed sizeof({}) = {} bytes exceeds max_bytes = {} bytes",
                p.c_type, layout.size, max_b
            ),
        );
    }
    if let Some(exact_b) = p.exact_bytes
        && layout.size != exact_b
    {
        diag.push(
            source,
            "PERSIST_EXACT_BYTES",
            format!(
                "computed sizeof({}) = {} bytes does not match exact_bytes = {} bytes",
                p.c_type, layout.size, exact_b
            ),
        );
    }
    if let (Some(holdup), Some(wc_ms)) = (p.board_holdup_ms, p.worst_case_write_ms())
        && wc_ms * 2 > holdup
    {
        diag.push(
            source,
            "PERSIST_HOLDUP_BUDGET",
            format!(
                "worst-case write time {wc_ms} ms exceeds 50% of BOARD_HOLDUP_MS ({holdup} ms)"
            ),
        );
    }

    let mut seen_vecs = BTreeSet::new();
    for gv in &p.golden_vectors {
        if !is_valid_c_ident(&gv.name) {
            diag.push(
                source,
                "PERSIST_GOLDEN_IDENT",
                format!("golden vector `{}` is not a valid C11 identifier", gv.name),
            );
        }
        if !seen_vecs.insert(gv.name.clone()) {
            diag.push(
                source,
                "PERSIST_GOLDEN_DUP",
                format!("duplicate golden vector `{}`", gv.name),
            );
        }
        if let Some(ref crc_f) = gv.auto_crc32_field {
            match p.fields.iter().find(|f| f.name == *crc_f) {
                Some(f) if f.ty == ScalarType::U32 && f.count == 1 => {}
                Some(_) => diag.push(
                    source,
                    "PERSIST_GOLDEN_CRC",
                    format!("auto_crc32_field `{crc_f}` must be scalar uint32_t"),
                ),
                None => diag.push(
                    source,
                    "PERSIST_GOLDEN_CRC",
                    format!("auto_crc32_field `{crc_f}` not found in fields"),
                ),
            }
        }
        if let Err(e) = p.encode_golden(gv) {
            diag.push(source, "PERSIST_GOLDEN_ENCODE", e);
        }
    }
}

fn validate_ipc(source: &str, p: &IpcPodSchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&p.name) || !is_valid_c_ident(&p.c_type) {
        diag.push(
            source,
            "IPC_IDENT",
            format!(
                "ipc name `{}` / c_type `{}` must be valid C11 identifiers",
                p.name, p.c_type
            ),
        );
    }
    if p.ring_capacity < 2 || !p.ring_capacity.is_power_of_two() {
        diag.push(
            source,
            "IPC_RING_POW2",
            format!(
                "ring_capacity {} must be a power of two >= 2",
                p.ring_capacity
            ),
        );
    }
    if let Some(cl) = p.cache_line_bytes
        && (cl < 4 || !cl.is_power_of_two())
    {
        diag.push(
            source,
            "IPC_CACHE_LINE",
            format!("cache_line_bytes {cl} must be a power of two >= 4"),
        );
    }
    validate_pod_fields(
        source,
        "IPC_POD_FIELD",
        &p.fields,
        &p.raw_pointer_fields,
        diag,
    );
    let layout = p.layout();
    if let Some(max_b) = p.max_bytes
        && layout.size > max_b
    {
        diag.push(
            source,
            "IPC_MAX_BYTES",
            format!(
                "computed sizeof({}) = {} bytes exceeds max_bytes = {} bytes",
                p.c_type, layout.size, max_b
            ),
        );
    }
}

fn validate_mod_abi(source: &str, m: &ModAbiSchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&m.name) {
        diag.push(
            source,
            "MOD_ABI_IDENT",
            format!("mod_abi name `{}` is not a valid C11 identifier", m.name),
        );
    }
    if let Some(addr) = m.fixed_addr
        && addr % 4 != 0
    {
        diag.push(
            source,
            "MOD_ABI_ALIGN",
            format!("fixed_addr 0x{addr:08X} must be 4-byte aligned"),
        );
    }

    let mut cap_names = BTreeSet::new();
    let mut cap_bits = BTreeSet::new();
    for cap in &m.capabilities {
        if !is_valid_c_ident(&cap.name) {
            diag.push(
                source,
                "MOD_ABI_CAP_IDENT",
                format!("capability `{}` is not a valid C11 identifier", cap.name),
            );
        }
        if cap.bit >= 32 {
            diag.push(
                source,
                "MOD_ABI_CAP_BIT",
                format!(
                    "capability `{}` bit {} must be in 0..=31",
                    cap.name, cap.bit
                ),
            );
        }
        if !cap_names.insert(cap.name.clone()) {
            diag.push(
                source,
                "MOD_ABI_CAP_DUP",
                format!("duplicate capability name `{}`", cap.name),
            );
        }
        if !cap_bits.insert(cap.bit) {
            diag.push(
                source,
                "MOD_ABI_CAP_BIT_DUP",
                format!("duplicate capability bit {}", cap.bit),
            );
        }
    }

    if m.methods.is_empty() {
        diag.push(
            source,
            "MOD_ABI_EMPTY",
            "mod_abi must define at least one method",
        );
        return;
    }

    let mut seen_slots = BTreeSet::new();
    let mut seen_names = BTreeSet::new();
    for (i, method) in m.methods.iter().enumerate() {
        if !is_valid_c_ident(&method.name) {
            diag.push(
                source,
                "MOD_ABI_METHOD_IDENT",
                format!("method `{}` is not a valid C11 identifier", method.name),
            );
        }
        if !seen_slots.insert(method.slot) {
            diag.push(
                source,
                "MOD_ABI_DUP_SLOT",
                format!(
                    "duplicate append-only slot {} on method `{}`",
                    method.slot, method.name
                ),
            );
        }
        if method.slot != i as u32 {
            diag.push(
                source,
                "MOD_ABI_SLOT_CONTIGUOUS",
                format!(
                    "method `{}` slot {} must be contiguous 0..N-1 (expected {i})",
                    method.name, method.slot
                ),
            );
        }
        if !seen_names.insert(method.name.clone()) {
            diag.push(
                source,
                "MOD_ABI_DUP_METHOD",
                format!("duplicate method name `{}`", method.name),
            );
        }
        for rc in &method.required_caps {
            if !cap_names.contains(rc) {
                diag.push(
                    source,
                    "MOD_ABI_UNKNOWN_CAP",
                    format!(
                        "method `{}` references undeclared capability `{rc}`",
                        method.name
                    ),
                );
            }
        }

        let scalar_params: BTreeSet<&str> = method
            .params
            .iter()
            .filter_map(|p| match p.ty {
                AbiParamType::Scalar(ScalarType::U16 | ScalarType::U32) => Some(p.name.as_str()),
                _ => None,
            })
            .collect();

        let mut pnames = BTreeSet::new();
        for param in &method.params {
            if !is_valid_c_ident(&param.name) {
                diag.push(
                    source,
                    "MOD_ABI_PARAM_IDENT",
                    format!(
                        "method `{}` param `{}` is not a valid C11 identifier",
                        method.name, param.name
                    ),
                );
            }
            if !pnames.insert(param.name.clone()) {
                diag.push(
                    source,
                    "MOD_ABI_DUP_PARAM",
                    format!("method `{}` duplicate param `{}`", method.name, param.name),
                );
            }
            match &param.ty {
                AbiParamType::ForbiddenRawPtr(raw) => diag.push(
                    source,
                    "MOD_ABI_NO_RAW_PTR",
                    format!(
                        "method `{}` param `{}` uses forbidden raw pointer `{raw}` (Confused Deputy hazard)",
                        method.name, param.name
                    ),
                ),
                AbiParamType::ConstBufPtr | AbiParamType::MutBufPtr => {
                    match param.len_param.as_deref() {
                        None => diag.push(
                            source,
                            "MOD_ABI_UNBOUNDED_BUF",
                            format!(
                                "method `{}` buffer pointer `{}` MUST declare `len_param` referencing a u16/u32 length parameter",
                                method.name, param.name
                            ),
                        ),
                        Some(lp) if !scalar_params.contains(lp) => diag.push(
                            source,
                            "MOD_ABI_BAD_LEN_PARAM",
                            format!(
                                "method `{}` buffer pointer `{}` len_param `{lp}` is not a u16/u32 parameter of this method",
                                method.name, param.name
                            ),
                        ),
                        _ => {}
                    }
                }
                AbiParamType::PodStructPtr { c_type, .. } => {
                    if !is_valid_c_ident(c_type) {
                        diag.push(
                            source,
                            "MOD_ABI_POD_TYPE",
                            format!(
                                "method `{}` param `{}` pod_type `{c_type}` is not a valid C11 identifier",
                                method.name, param.name
                            ),
                        );
                    }
                }
                AbiParamType::Scalar(_) => {}
            }
        }
    }
}

fn parse_u64_expr(s: &str) -> Result<u64, ()> {
    let t = s.trim().trim_end_matches(['u', 'U']);
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|_| ())
    } else {
        t.parse::<u64>().map_err(|_| ())
    }
}

fn validate_edge_698(source: &str, r: &Edge698RegistrySchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&r.name) || !is_valid_c_ident(&r.prefix) {
        diag.push(
            source,
            "EDGE698_IDENT",
            format!(
                "edge_698_registry name `{}` / prefix `{}` must be valid C11 identifiers",
                r.name, r.prefix
            ),
        );
    }
    if r.objects.is_empty() {
        diag.push(
            source,
            "EDGE698_EMPTY",
            "edge_698_registry must define at least one object",
        );
        return;
    }

    let mut seen_ois: BTreeMap<u16, String> = BTreeMap::new();
    for (idx, obj) in r.objects.iter().enumerate() {
        if !is_valid_c_ident(&obj.name) {
            diag.push(
                source,
                "EDGE698_IDENT",
                format!(
                    "objects[{idx}] (0x{:04X}) name `{}` is not a valid C11 identifier",
                    obj.oi, obj.name
                ),
            );
        }
        if let Some(prev) = seen_ois.insert(obj.oi, obj.name.clone()) {
            diag.push(
                source,
                "EDGE698_DUP_OI",
                format!(
                    "duplicate OI 0x{:04X} between `{prev}` and `{}`",
                    obj.oi, obj.name
                ),
            );
        }
        if obj.class_id == 0 || obj.class_id > 26 {
            diag.push(
                source,
                "EDGE698_CLASS_ID",
                format!(
                    "object 0x{:04X} (`{}`) class_id {} out of valid range 1..=26",
                    obj.oi, obj.name, obj.class_id
                ),
            );
        }
        check_dup_u8(
            source,
            "EDGE698_DUP_ATTR_MASK",
            obj.oi,
            "attr_mask",
            &obj.attr_mask,
            diag,
        );
        check_dup_u8(
            source,
            "EDGE698_DUP_METHOD_MASK",
            obj.oi,
            "method_mask",
            &obj.method_mask,
            diag,
        );

        let mut seen_acl_attrs = BTreeSet::new();
        for a in &obj.acl.attrs {
            if !seen_acl_attrs.insert(a.id) {
                diag.push(
                    source,
                    "EDGE698_DUP_ACL_ATTR",
                    format!("object 0x{:04X} duplicate acl.attrs id {}", obj.oi, a.id),
                );
            }
        }
        check_dup_u8(
            source,
            "EDGE698_DUP_ACL_METHOD",
            obj.oi,
            "acl.methods",
            &obj.acl.methods,
            diag,
        );

        if obj.acl.attrs.len() >= 128 || obj.acl.methods.len() >= 128 {
            diag.push(
                source,
                "EDGE698_ACL_LEN_LIMIT",
                format!(
                    "object 0x{:04X} acl attrs ({}) / methods ({}) must each be < 128 for 1-byte A-XDR length",
                    obj.oi,
                    obj.acl.attrs.len(),
                    obj.acl.methods.len()
                ),
            );
        }

        for (slot_name, sym) in obj.handler_symbols() {
            if let Some(s) = sym
                && !is_valid_c_ident(s)
            {
                diag.push(
                    source,
                    "EDGE698_HANDLER_IDENT",
                    format!(
                        "object 0x{:04X} `{slot_name}` symbol `{s}` is not a valid C11 identifier",
                        obj.oi
                    ),
                );
            }
        }

        if obj.param_whitelist && obj.class_id != 8 {
            diag.push(
                source,
                "EDGE698_PARAM_CLASS8",
                format!(
                    "object 0x{:04X} sets param_whitelist=true but class_id is {} (only class_id=8 allowed)",
                    obj.oi, obj.class_id
                ),
            );
        }

        if obj.acl.exclude && (!obj.acl.attrs.is_empty() || !obj.acl.methods.is_empty()) {
            diag.push(
                source,
                "EDGE698_ACL_CONTRADICTION",
                format!(
                    "object 0x{:04X} sets acl.exclude=true with non-empty acl.attrs/acl.methods",
                    obj.oi
                ),
            );
        }
    }
}

fn check_dup_u8(
    source: &str,
    rule_id: &'static str,
    oi: u16,
    label: &str,
    ids: &[u8],
    diag: &mut SchemaDiagnostics,
) {
    let mut seen = BTreeSet::new();
    for &id in ids {
        if !seen.insert(id) {
            diag.push(
                source,
                rule_id,
                format!("object 0x{oi:04X} duplicate id {id} in `{label}`"),
            );
        }
    }
}

fn validate_edge_point(source: &str, m: &EdgePointMappingSchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&m.name) || !is_valid_c_ident(&m.prefix) {
        diag.push(
            source,
            "EDGE_PT_IDENT",
            format!(
                "edge_point_mapping name `{}` / prefix `{}` must be valid C11 identifiers",
                m.name, m.prefix
            ),
        );
    }
    if m.points.is_empty() {
        diag.push(
            source,
            "EDGE_PT_EMPTY",
            "edge_point_mapping must define at least one point",
        );
        return;
    }
    if m.points.len() > usize::from(u16::MAX) {
        diag.push(
            source,
            "EDGE_PT_CAPACITY",
            format!(
                "point count {} exceeds uint16_t reverse-index max ({})",
                m.points.len(),
                u16::MAX
            ),
        );
    }

    let mut seen_handles: BTreeMap<u32, String> = BTreeMap::new();
    let mut seen_proto_keys: BTreeMap<u64, String> = BTreeMap::new();
    for (idx, pt) in m.points.iter().enumerate() {
        if !is_valid_c_ident(&pt.name) {
            diag.push(
                source,
                "EDGE_PT_IDENT",
                format!(
                    "points[{idx}] (handle {}) name `{}` is not a valid C11 identifier",
                    pt.handle, pt.name
                ),
            );
        }
        if let Some(ref raw) = pt.forbidden_raw_addr {
            diag.push(
                source,
                "EDGE_PT_NO_RAW_ADDR",
                format!(
                    "points[{idx}] (`{}`) contains forbidden raw memory address / pointer `{raw}`",
                    pt.name
                ),
            );
        }
        if let Some(prev) = seen_handles.insert(pt.handle, pt.name.clone()) {
            diag.push(
                source,
                "EDGE_PT_DUP_HANDLE",
                format!(
                    "duplicate handle {} between `{prev}` and `{}`",
                    pt.handle, pt.name
                ),
            );
        }
        let pkey = pt.address.proto_key();
        if let Some(prev) = seen_proto_keys.insert(pkey, pt.name.clone()) {
            diag.push(
                source,
                "EDGE_PT_DUP_PROTO_KEY",
                format!(
                    "duplicate protocol key 0x{pkey:016X} between `{prev}` and `{}`",
                    pt.name
                ),
            );
        }
        if pt.address.protocol() != m.protocol {
            diag.push(
                source,
                "EDGE_PT_ADDR",
                format!(
                    "point `{}` address protocol {:?} does not match schema protocol {:?}",
                    pt.name,
                    pt.address.protocol(),
                    m.protocol
                ),
            );
        }
        if !pt.scale.is_finite() || !pt.offset.is_finite() || !pt.deadband.is_finite() {
            diag.push(
                source,
                "EDGE_PT_FINITE_FLOAT",
                format!(
                    "point `{}` scale/offset/deadband must be finite numbers (got scale={}, offset={}, deadband={})",
                    pt.name, pt.scale, pt.offset, pt.deadband
                ),
            );
        }
        if pt.deadband < 0.0 {
            diag.push(
                source,
                "EDGE_PT_NEG_DEADBAND",
                format!(
                    "point `{}` deadband {} must be >= 0.0",
                    pt.name, pt.deadband
                ),
            );
        }
        if pt.access == EdgeAccess::Control {
            match pt.control_route.as_deref() {
                None => diag.push(
                    source,
                    "EDGE_PT_CONTROL_ROUTE",
                    format!(
                        "point `{}` has access=CONTROL but no `control_route` C identifier",
                        pt.name
                    ),
                ),
                Some(r) if !is_valid_c_ident(r) => diag.push(
                    source,
                    "EDGE_PT_CONTROL_ROUTE",
                    format!(
                        "point `{}` control_route `{r}` is not a valid C identifier (forbids raw io/raw bypass)",
                        pt.name
                    ),
                ),
                _ => {}
            }
        } else if let Some(ref r) = pt.control_route
            && !is_valid_c_ident(r)
        {
            diag.push(
                source,
                "EDGE_PT_CONTROL_ROUTE",
                format!(
                    "point `{}` control_route `{r}` is not a valid C identifier",
                    pt.name
                ),
            );
        }

        match &pt.address {
            PointAddress::Modbus { fc, count, .. } => {
                if !matches!(*fc, 1 | 2 | 3 | 4 | 5 | 6 | 15 | 16) {
                    diag.push(
                        source,
                        "EDGE_PT_ADDR",
                        format!(
                            "point `{}` invalid Modbus function code {fc} (allowed: 1,2,3,4,5,6,15,16)",
                            pt.name
                        ),
                    );
                }
                if *count == 0 {
                    diag.push(
                        source,
                        "EDGE_PT_ADDR",
                        format!("point `{}` Modbus register count must be >= 1", pt.name),
                    );
                }
            }
            PointAddress::Iec104 { ioa, asdu_type, .. } => {
                if *ioa > 0x00FF_FFFF {
                    diag.push(
                        source,
                        "EDGE_PT_ADDR",
                        format!(
                            "point `{}` IEC 104 IOA 0x{ioa:X} exceeds 24-bit max 0xFFFFFF",
                            pt.name
                        ),
                    );
                }
                if *asdu_type == 0 {
                    diag.push(
                        source,
                        "EDGE_PT_ADDR",
                        format!("point `{}` IEC 104 asdu_type must be >= 1", pt.name),
                    );
                }
            }
            PointAddress::Iec61850Mms { mms_ref } => {
                if mms_ref.trim().is_empty()
                    || mms_ref.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7F)
                {
                    diag.push(
                        source,
                        "EDGE_PT_ADDR",
                        format!(
                            "point `{}` IEC 61850 mms_ref must be a non-empty printable string",
                            pt.name
                        ),
                    );
                }
            }
            PointAddress::ZcTopic { .. } => {}
        }
    }
}

fn validate_parameter_table(source: &str, p: &ParameterTableSchema, diag: &mut SchemaDiagnostics) {
    if !is_valid_c_ident(&p.name)
        || !is_valid_c_ident(&p.prefix)
        || !is_valid_c_ident(&p.legacy_symbol)
    {
        diag.push(
            source,
            "PARAM_IDENT",
            format!(
                "parameter_table name `{}`, prefix `{}` and legacy_symbol `{}` must be valid C11 identifiers",
                p.name, p.prefix, p.legacy_symbol
            ),
        );
    }
    if p.entries.is_empty() {
        diag.push(
            source,
            "PARAM_EMPTY",
            "parameter_table must define at least one entry",
        );
        return;
    }
    if p.capacity == 0 || p.capacity > PARAM_ID_DOMAIN {
        diag.push(
            source,
            "PARAM_CAPACITY",
            format!("capacity {} must be in 1..={PARAM_ID_DOMAIN}", p.capacity),
        );
    }

    if p.layout == ParameterLayout::Compact {
        let mut block: u64 = 0;
        for (idx, entry) in p.entries.iter().enumerate() {
            let Some(len) = entry.item_len else {
                diag.push(
                    source,
                    "PARAM_COMPACT_LEN",
                    format!("entries[{idx}] compact entry must declare len >= 1"),
                );
                continue;
            };
            if len == 0 {
                diag.push(
                    source,
                    "PARAM_COMPACT_LEN",
                    format!("entries[{idx}] compact entry must declare len >= 1"),
                );
                continue;
            }
            let expected = u64::from(entry.range.count()) * u64::from(len) + 2;
            if entry.range.count() > 255 || len > 255 {
                diag.push(
                    source,
                    "PARAM_COMPACT_RANGE",
                    format!(
                        "entries[{idx}] compact row covers {} ids of {} bytes; count and len must fit uint8_t",
                        entry.range.count(),
                        len
                    ),
                );
            }
            if u64::from(entry.size) != expected {
                diag.push(
                    source,
                    "PARAM_COMPACT_SIZE",
                    format!(
                        "entries[{idx}] size {} does not match count*len+2 = {expected}",
                        entry.size
                    ),
                );
            }
            block += expected;
        }
        if block > u64::from(u16::MAX) {
            diag.push(
                source,
                "PARAM_COMPACT_OVERFLOW",
                format!("compact parameter block is {block} bytes, exceeding uint16_t max (65535)"),
            );
        }
    }

    match p.role {
        ParameterRole::Profile => {
            if p.merges_into.is_some() {
                diag.push(
                    source,
                    "PARAM_MERGE_ROLE",
                    "profile table must not set `merges_into`; only a customer fragment does",
                );
            }
            if p.merge != ParameterMerge::Append {
                diag.push(
                    source,
                    "PARAM_MERGE_ROLE",
                    "profile table must not declare `merge: override`; the rule belongs to the customer fragment",
                );
            }
        }
        ParameterRole::Customer => match p.merges_into.as_deref() {
            None => diag.push(
                source,
                "PARAM_FRAGMENT_TARGET",
                "customer fragment must set `merges_into` to the profile table name",
            ),
            Some(target) if !is_valid_c_ident(target) => diag.push(
                source,
                "PARAM_FRAGMENT_TARGET",
                format!("customer fragment `merges_into` target `{target}` is not a valid C11 identifier"),
            ),
            Some(target) if target == p.name => diag.push(
                source,
                "PARAM_FRAGMENT_TARGET",
                "customer fragment cannot merge into itself",
            ),
            Some(_) => {}
        },
    }

    let mut spans: Vec<(IdRange, usize)> = Vec::with_capacity(p.entries.len());
    for (idx, entry) in p.entries.iter().enumerate() {
        if entry.range.first > entry.range.last {
            diag.push(
                source,
                "PARAM_ID_ORDER",
                format!(
                    "entries[{idx}] ids first 0x{:04X} > last 0x{:04X}",
                    entry.range.first, entry.range.last
                ),
            );
            continue;
        }
        if entry.size == 0 {
            diag.push(
                source,
                "PARAM_SIZE",
                format!("entries[{idx}] size must be >= 1 byte"),
            );
        }
        if entry.repeat == 0 {
            diag.push(
                source,
                "PARAM_REPEAT",
                format!("entries[{idx}] repeat must be >= 1"),
            );
        }
        if let Some(symbol) = &entry.default_symbol
            && !is_valid_c_ident(symbol)
        {
            diag.push(
                source,
                "PARAM_DEFAULT_IDENT",
                format!("entries[{idx}] default symbol `{symbol}` is not a valid C11 identifier"),
            );
        }
        let span = u64::from(entry.range.count().saturating_sub(1)) * u64::from(entry.size);
        if u64::from(entry.addr) + span > u64::from(u32::MAX) {
            diag.push(
                source,
                "PARAM_ADDR_OVERFLOW",
                format!(
                    "entries[{idx}] addr 0x{:08X} + {} ids * {} B overflows uint32_t",
                    entry.addr,
                    entry.range.count(),
                    entry.size
                ),
            );
        }
        if u64::from(entry.offset) + span > u64::from(u32::MAX) {
            diag.push(
                source,
                "PARAM_OFFSET_OVERFLOW",
                format!(
                    "entries[{idx}] offset 0x{:08X} + {} ids * {} B overflows uint32_t",
                    entry.offset,
                    entry.range.count(),
                    entry.size
                ),
            );
        }
        spans.push((entry.range, idx));
    }

    spans.sort_by_key(|(range, idx)| (range.first, range.last, *idx));
    for pair in spans.windows(2) {
        let (left, left_idx) = pair[0];
        let (right, right_idx) = pair[1];
        if !left.overlaps(right) {
            continue;
        }
        if left == right {
            diag.push(
                source,
                "PARAM_DUPLICATE_ID",
                format!(
                    "duplicate ids 0x{:04X}..0x{:04X} between entries[{left_idx}] and entries[{right_idx}]",
                    left.first, left.last
                ),
            );
        } else {
            diag.push(
                source,
                "PARAM_ID_OVERLAP",
                format!(
                    "overlapping ids between entries[{left_idx}] 0x{:04X}..0x{:04X} and entries[{right_idx}] 0x{:04X}..0x{:04X}",
                    left.first, left.last, right.first, right.last
                ),
            );
        }
    }

    let total = p.id_count();
    if total > u64::from(p.capacity) {
        diag.push(
            source,
            "PARAM_CAPACITY",
            format!(
                "table covers {total} ids, exceeding capacity {}",
                p.capacity
            ),
        );
    }

    let mut init: Vec<(IdRange, usize)> = p
        .init_direct
        .iter()
        .copied()
        .enumerate()
        .map(|(idx, range)| (range, idx))
        .collect();
    for (range, idx) in &init {
        if range.first > range.last {
            diag.push(
                source,
                "PARAM_INIT_ORDER",
                format!(
                    "init_direct[{idx}] first 0x{:04X} > last 0x{:04X}",
                    range.first, range.last
                ),
            );
        }
    }
    init.sort_by_key(|(range, idx)| (range.first, range.last, *idx));
    for pair in init.windows(2) {
        let (left, left_idx) = pair[0];
        let (right, right_idx) = pair[1];
        if left.overlaps(right) {
            diag.push(
                source,
                "PARAM_INIT_OVERLAP",
                format!(
                    "init_direct[{left_idx}] 0x{:04X}..0x{:04X} overlaps init_direct[{right_idx}] 0x{:04X}..0x{:04X}",
                    left.first, left.last, right.first, right.last
                ),
            );
        }
    }
}
