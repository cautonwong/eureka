use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Number, Value};

use crate::adapters::yaml_parser::parse_yaml;
use crate::domain::document::SchemaDocument;
use crate::domain::edge_698::{
    AclAttr, AclRights, Edge698Acl, Edge698Object, Edge698RegistrySchema, Edge698Scope, Edge698Tier,
};
use crate::domain::edge_point::{
    EdgeAccess, EdgePointEntry, EdgePointMappingSchema, EdgePointProtocol, EdgeValueType,
    ModbusRegType, PointAddress,
};
use crate::domain::error::SchemaError;
use crate::domain::ipc::IpcPodSchema;
use crate::domain::mod_abi::{AbiCapability, AbiMethod, AbiParam, AbiParamType, ModAbiSchema};
use crate::domain::parameter_table::{
    IdRange, PARAM_ID_DOMAIN, ParameterEntry, ParameterLayout, ParameterMerge, ParameterRole,
    ParameterTableSchema,
};
use crate::domain::persistence::{GoldenValue, GoldenVector, PersistenceSchema};
use crate::domain::protocol::{
    DlmsObis, ObjKind, PermSec, ProtocolFamily, ProtocolObject, ProtocolSchema, U32Bounds, WireType,
};
use crate::domain::types::{Endian, PodField, ScalarType, looks_like_raw_pointer};
use crate::ports::{ArtifactStore, GeneratedArtifact, LoadedSchema, SchemaReader};

/// Parse a YAML, TOML, or JSON schema string into a strongly-typed `SchemaDocument`.
pub fn parse_schema_str(source: &str, raw: &str) -> Result<SchemaDocument, SchemaError> {
    let lower = source.to_ascii_lowercase();
    let val = if lower.ends_with(".toml") {
        parse_toml_to_json(raw).map_err(|e| SchemaError::new(source, "PARSE_TOML", e))?
    } else if lower.ends_with(".json") {
        serde_json::from_str::<Value>(raw)
            .map_err(|e| SchemaError::new(source, "PARSE_JSON", e.to_string()))?
    } else {
        parse_yaml(raw).map_err(|e| SchemaError::new(source, "PARSE_YAML", e))?
    };

    decode_document(source, &val)
}

fn parse_toml_to_json(raw: &str) -> Result<Value, String> {
    let doc = raw
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    Ok(toml_table_to_json(doc.as_table()))
}

fn toml_table_to_json(tbl: &toml_edit::Table) -> Value {
    let mut map = Map::new();
    for (k, item) in tbl.iter() {
        map.insert(k.to_string(), toml_item_to_json(item));
    }
    Value::Object(map)
}

fn toml_item_to_json(item: &toml_edit::Item) -> Value {
    match item {
        toml_edit::Item::None => Value::Null,
        toml_edit::Item::Value(v) => toml_val_to_json(v),
        toml_edit::Item::Table(t) => toml_table_to_json(t),
        toml_edit::Item::ArrayOfTables(arr) => {
            Value::Array(arr.iter().map(toml_table_to_json).collect())
        }
    }
}

fn toml_val_to_json(v: &toml_edit::Value) -> Value {
    match v {
        toml_edit::Value::String(s) => Value::String(s.value().clone()),
        toml_edit::Value::Integer(i) => Value::Number(Number::from(*i.value())),
        toml_edit::Value::Float(f) => Number::from_f64(*f.value())
            .map(Value::Number)
            .unwrap_or(Value::Null),
        toml_edit::Value::Boolean(b) => Value::Bool(*b.value()),
        toml_edit::Value::Datetime(dt) => Value::String(dt.value().to_string()),
        toml_edit::Value::Array(a) => Value::Array(a.iter().map(toml_val_to_json).collect()),
        toml_edit::Value::InlineTable(t) => {
            let mut map = Map::new();
            for (k, val) in t.iter() {
                map.insert(k.to_string(), toml_val_to_json(val));
            }
            Value::Object(map)
        }
    }
}

fn decode_document(source: &str, root: &Value) -> Result<SchemaDocument, SchemaError> {
    let obj = root
        .as_object()
        .ok_or_else(|| SchemaError::new(source, "SCHEMA_ROOT", "root must be a mapping"))?;
    let kind = req_str(source, obj, "kind")?;
    match kind.to_ascii_lowercase().as_str() {
        "protocol" => Ok(SchemaDocument::Protocol(decode_protocol(source, obj)?)),
        "persistence" => Ok(SchemaDocument::Persistence(decode_persistence(
            source, obj,
        )?)),
        "ipc_pod" | "ipc" => Ok(SchemaDocument::IpcPod(decode_ipc(source, obj)?)),
        "mod_abi" | "abi" => Ok(SchemaDocument::ModAbi(decode_mod_abi(source, obj)?)),
        "edge_698_registry" => Ok(SchemaDocument::Edge698Registry(decode_edge_698(
            source, obj,
        )?)),
        "edge_point_mapping" => Ok(SchemaDocument::EdgePointMapping(decode_edge_point(
            source, obj,
        )?)),
        "parameter_table" => Ok(SchemaDocument::ParameterTable(decode_parameter_table(
            source, obj,
        )?)),
        other => Err(SchemaError::new(
            source,
            "SCHEMA_KIND",
            format!(
                "unsupported schema kind `{other}` (expected protocol, persistence, ipc_pod, mod_abi, edge_698_registry, edge_point_mapping, or parameter_table)"
            ),
        )),
    }
}

fn decode_protocol(source: &str, obj: &Map<String, Value>) -> Result<ProtocolSchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let prefix = opt_str(obj, "prefix").unwrap_or_else(|| name.clone());
    let proto_str = req_str(source, obj, "protocol")?;
    let protocol = ProtocolFamily::parse(&proto_str).ok_or_else(|| {
        SchemaError::new(
            source,
            "PROTO_FAMILY",
            format!("unknown protocol `{proto_str}` (expected dl698, dl645, or dlms)"),
        )
    })?;
    let schema_version = opt_u32(source, obj, "schema_version")?.unwrap_or(1);
    let packed_requested = obj.get("packed").and_then(Value::as_bool).unwrap_or(false);

    let raw_objs = obj
        .get("objects")
        .and_then(Value::as_array)
        .ok_or_else(|| SchemaError::new(source, "PROTO_OBJECTS", "missing `objects` array"))?;

    let mut objects = Vec::with_capacity(raw_objs.len());
    for (idx, item) in raw_objs.iter().enumerate() {
        let m = item.as_object().ok_or_else(|| {
            SchemaError::new(
                source,
                "PROTO_OBJECT",
                format!("objects[{idx}] must be a mapping"),
            )
        })?;

        let obis = if let Some(obis_str) = opt_str(m, "obis") {
            let code = DlmsObis::parse_code(&obis_str).ok_or_else(|| {
                SchemaError::new(
                    source,
                    "PROTO_OBIS",
                    format!("objects[{idx}] invalid OBIS `{obis_str}` (expected A.B.C.D.E.F)"),
                )
            })?;
            let class_id = opt_u32(source, m, "class_id")?.unwrap_or(1) as u16;
            let attr_id = opt_u32(source, m, "attr_id")?.unwrap_or(2) as u8;
            Some(DlmsObis {
                class_id,
                code,
                attr_id,
            })
        } else {
            None
        };

        let (key, key_expr) = if let Some(k_val) = m.get("key") {
            let k = parse_u32_val(source, "key", k_val)?;
            (k, format!("0x{k:08X}"))
        } else if let Some(ref ob) = obis {
            let k = ob.packed_key();
            (
                k,
                format!(
                    "obis(c={}, {}, a={})",
                    ob.class_id,
                    ob.format_code(),
                    ob.attr_id
                ),
            )
        } else {
            return Err(SchemaError::new(
                source,
                "PROTO_KEY",
                format!("objects[{idx}] must specify `key` (or `obis` for DLMS)"),
            ));
        };

        let kind_str = req_str(source, m, "kind")?;
        let kind = ObjKind::parse(&kind_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "PROTO_OBJ_KIND",
                format!("objects[{idx}] unknown kind `{kind_str}`"),
            )
        })?;

        let wt_str = req_str(source, m, "wire_type")?;
        let wire_type = WireType::parse(&wt_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "PROTO_WIRE_TYPE",
                format!("objects[{idx}] unknown wire_type `{wt_str}`"),
            )
        })?;

        let perm_sec = parse_perm_sec(source, m, idx)?;
        let sub_id = match m.get("sub_id") {
            Some(v) => value_to_c_expr(v),
            None => "0u".to_string(),
        };
        let arg_or_fn = match m.get("arg_or_fn").or_else(|| m.get("arg")) {
            Some(v) => value_to_c_expr(v),
            None => "0u".to_string(),
        };
        let custom_handler = opt_str(m, "custom_handler");
        let bounds = if let Some(bv) = m.get("bounds") {
            let bm = bv.as_object().ok_or_else(|| {
                SchemaError::new(
                    source,
                    "PROTO_BOUNDS",
                    format!("objects[{idx}].bounds must be a mapping {{ min, max }}"),
                )
            })?;
            let min = parse_u32_val(
                source,
                "bounds.min",
                bm.get("min").ok_or_else(|| {
                    SchemaError::new(source, "PROTO_BOUNDS", "bounds missing `min`")
                })?,
            )?;
            let max = parse_u32_val(
                source,
                "bounds.max",
                bm.get("max").ok_or_else(|| {
                    SchemaError::new(source, "PROTO_BOUNDS", "bounds missing `max`")
                })?,
            )?;
            Some(U32Bounds { min, max })
        } else {
            None
        };

        let forbidden_raw_addr = m
            .get("ram_addr")
            .or_else(|| m.get("raw_ptr"))
            .or_else(|| m.get("addr"))
            .map(value_to_c_expr);

        objects.push(ProtocolObject {
            key,
            key_expr,
            obis,
            kind,
            wire_type,
            perm_sec,
            sub_id,
            arg_or_fn,
            custom_handler,
            bounds,
            doc: opt_str(m, "doc"),
            forbidden_raw_addr,
        });
    }

    Ok(ProtocolSchema {
        name,
        prefix,
        protocol,
        schema_version,
        packed_requested,
        objects,
    })
}

fn decode_parameter_table(
    source: &str,
    obj: &Map<String, Value>,
) -> Result<ParameterTableSchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let prefix = opt_str(obj, "prefix").unwrap_or_else(|| name.clone());
    let role_text = opt_str(obj, "role").unwrap_or_else(|| "profile".to_string());
    let role = ParameterRole::parse(&role_text).ok_or_else(|| {
        SchemaError::new(
            source,
            "PARAM_ROLE",
            format!("unknown role `{role_text}` (expected profile or customer)"),
        )
    })?;
    let merges_into = opt_str(obj, "merges_into");
    let merge_text = opt_str(obj, "merge").unwrap_or_else(|| "append".to_string());
    let merge = ParameterMerge::parse(&merge_text).ok_or_else(|| {
        SchemaError::new(
            source,
            "PARAM_MERGE_RULE",
            format!("unknown merge rule `{merge_text}` (expected append or override)"),
        )
    })?;
    let capacity = opt_u32(source, obj, "capacity")?.unwrap_or(PARAM_ID_DOMAIN);
    let legacy_symbol =
        opt_str(obj, "legacy_symbol").unwrap_or_else(|| "parameter_item".to_string());
    let layout_text = opt_str(obj, "layout").unwrap_or_else(|| "tuple".to_string());
    let layout = ParameterLayout::parse(&layout_text).ok_or_else(|| {
        SchemaError::new(
            source,
            "PARAM_LAYOUT",
            format!("unknown layout `{layout_text}` (expected tuple or compact)"),
        )
    })?;

    let mut init_direct = Vec::new();
    if let Some(arr) = obj.get("init_direct").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            init_direct.push(decode_id_range(
                source,
                &format!("init_direct[{idx}]"),
                item,
            )?);
        }
    }

    let raw_entries = obj
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| SchemaError::new(source, "PARAM_ENTRIES", "missing `entries` array"))?;

    let mut entries = Vec::with_capacity(raw_entries.len());
    for (idx, item) in raw_entries.iter().enumerate() {
        let m = item.as_object().ok_or_else(|| {
            SchemaError::new(
                source,
                "PARAM_ENTRY",
                format!("entries[{idx}] must be a mapping"),
            )
        })?;
        let range = if let Some(v) = m.get("ids") {
            decode_id_range(source, &format!("entries[{idx}].ids"), v)?
        } else if let Some(v) = m.get("id") {
            let id = parse_u32_val(source, "id", v)?;
            IdRange::single(u16::try_from(id).map_err(|_| {
                SchemaError::new(
                    source,
                    "PARAM_ID_RANGE",
                    format!("entries[{idx}].id {id} overflows uint16_t (0..=65535)"),
                )
            })?)
        } else {
            return Err(SchemaError::new(
                source,
                "PARAM_ENTRY_IDS",
                format!("entries[{idx}] must define `id` or `ids`"),
            ));
        };
        let mut item_len = None;
        if let Some(v) = m.get("len").filter(|v| !v.is_null()) {
            item_len = Some(
                parse_u32_val(source, &format!("entries[{idx}].len"), v).map_err(|_| {
                    SchemaError::new(
                        source,
                        "PARAM_COMPACT_LEN",
                        format!("entries[{idx}].len must be an integer in 0..=4294967295"),
                    )
                })?,
            );
        }

        let (return_code, addr, size, offset) = if layout == ParameterLayout::Compact {
            if m.contains_key("addr")
                || m.contains_key("size")
                || m.contains_key("offset")
                || m.contains_key("return_code")
            {
                return Err(SchemaError::new(
                    source,
                    "PARAM_COMPACT_FIELD",
                    format!(
                        "entries[{idx}] declares a derived field (`addr`, `size`, `offset`, or `return_code`) in a compact table; compact rows derive these from `count` and `len`"
                    ),
                ));
            }
            let len = item_len.filter(|len| *len >= 1).ok_or_else(|| {
                SchemaError::new(
                    source,
                    "PARAM_COMPACT_LEN",
                    format!("entries[{idx}] compact entry must declare len >= 1"),
                )
            })?;
            let size = range
                .count()
                .checked_mul(len)
                .and_then(|value| value.checked_add(2))
                .ok_or_else(|| {
                    SchemaError::new(
                        source,
                        "PARAM_COMPACT_LEN",
                        format!(
                            "entries[{idx}] count * len + 2 overflows uint32_t (count {}, len {len})",
                            range.count()
                        ),
                    )
                })?;
            (1, 0, size, 0)
        } else {
            (
                opt_i32(source, m, "return_code")?.unwrap_or(0),
                opt_u32(source, m, "addr")?.unwrap_or(0),
                opt_u32(source, m, "size")?.unwrap_or(1),
                opt_u32(source, m, "offset")?.unwrap_or(0),
            )
        };
        let overridable = m
            .get("overridable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let default_symbol = opt_str(m, "default");
        let repeat_raw = opt_u32(source, m, "repeat")?.unwrap_or(1);
        let repeat = u16::try_from(repeat_raw).map_err(|_| {
            SchemaError::new(
                source,
                "PARAM_REPEAT",
                format!("entries[{idx}].repeat {repeat_raw} overflows uint16_t"),
            )
        })?;
        entries.push(ParameterEntry {
            range,
            return_code,
            addr,
            size,
            offset,
            overridable,
            default_symbol,
            repeat,
            item_len,
        });
    }

    Ok(ParameterTableSchema {
        name,
        prefix,
        role,
        merges_into,
        merge,
        layout,
        capacity,
        legacy_symbol,
        init_direct,
        entries,
    })
}

fn decode_id_range(source: &str, field: &str, value: &Value) -> Result<IdRange, SchemaError> {
    let (first_raw, last_raw) = match value {
        Value::Object(m) => {
            let first = m.get("first").ok_or_else(|| {
                SchemaError::new(source, "PARAM_ID_RANGE", format!("{field} missing `first`"))
            })?;
            let last = m.get("last").ok_or_else(|| {
                SchemaError::new(source, "PARAM_ID_RANGE", format!("{field} missing `last`"))
            })?;
            (first, last)
        }
        Value::Array(arr) if arr.len() == 2 => (&arr[0], &arr[1]),
        Value::Number(_) => (value, value),
        Value::String(text) => {
            let Some((first, last)) = text.split_once("..") else {
                return Err(SchemaError::new(
                    source,
                    "PARAM_ID_RANGE",
                    format!("{field} string `{text}` must be `first..last`"),
                ));
            };
            return id_range_from_text(source, field, first.trim(), last.trim());
        }
        _ => {
            return Err(SchemaError::new(
                source,
                "PARAM_ID_RANGE",
                format!(
                    "{field} must be `{{ first, last }}`, `[first, last]`, a single id, or `first..last`"
                ),
            ));
        }
    };
    id_range_from_values(source, field, first_raw, last_raw)
}

fn id_range_from_text(
    source: &str,
    field: &str,
    first: &str,
    last: &str,
) -> Result<IdRange, SchemaError> {
    id_range_from_values(
        source,
        field,
        &Value::String(first.to_string()),
        &Value::String(last.to_string()),
    )
}

fn id_range_from_values(
    source: &str,
    field: &str,
    first_value: &Value,
    last_value: &Value,
) -> Result<IdRange, SchemaError> {
    let first = parse_u32_val(source, &format!("{field}.first"), first_value)?;
    let last = parse_u32_val(source, &format!("{field}.last"), last_value)?;
    let first = u16::try_from(first).map_err(|_| {
        SchemaError::new(
            source,
            "PARAM_ID_RANGE",
            format!("{field}.first {first} overflows uint16_t (0..=65535)"),
        )
    })?;
    let last = u16::try_from(last).map_err(|_| {
        SchemaError::new(
            source,
            "PARAM_ID_RANGE",
            format!("{field}.last {last} overflows uint16_t (0..=65535)"),
        )
    })?;
    Ok(IdRange { first, last })
}

fn parse_perm_sec(
    source: &str,
    m: &Map<String, Value>,
    idx: usize,
) -> Result<PermSec, SchemaError> {
    let mut ps = PermSec {
        read: false,
        write: false,
        action: false,
        ir_gate: m.get("ir_gate").and_then(Value::as_bool).unwrap_or(false),
        sec_level: opt_u32(source, m, "sec_level")?.unwrap_or(0) as u8,
    };

    if let Some(pv) = m.get("perm") {
        match pv {
            Value::Array(arr) => {
                for flag in arr {
                    let s = flag.as_str().unwrap_or("").to_ascii_uppercase();
                    apply_perm_flag(source, idx, &s, &mut ps)?;
                }
            }
            Value::String(s) => {
                for tok in s.split(['|', ',', '+']) {
                    apply_perm_flag(source, idx, &tok.trim().to_ascii_uppercase(), &mut ps)?;
                }
            }
            _ => {
                return Err(SchemaError::new(
                    source,
                    "PROTO_PERM",
                    format!("objects[{idx}].perm must be a string or array"),
                ));
            }
        }
    }
    Ok(ps)
}

fn apply_perm_flag(
    source: &str,
    idx: usize,
    flag: &str,
    ps: &mut PermSec,
) -> Result<(), SchemaError> {
    match flag {
        "R" | "RO" | "READ" => ps.read = true,
        "W" | "WO" | "WRITE" => ps.write = true,
        "RW" => {
            ps.read = true;
            ps.write = true;
        }
        "ACT" | "ACTION" => ps.action = true,
        "IR" | "IR_GATE" => ps.ir_gate = true,
        "" => {}
        other => {
            return Err(SchemaError::new(
                source,
                "PROTO_PERM",
                format!("objects[{idx}] unknown perm flag `{other}`"),
            ));
        }
    }
    Ok(())
}

fn decode_pod_fields(
    source: &str,
    obj: &Map<String, Value>,
) -> Result<(Vec<PodField>, Vec<String>), SchemaError> {
    let raw_fields = obj
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| SchemaError::new(source, "STRUCT_FIELDS", "missing `fields` array"))?;

    let mut fields = Vec::with_capacity(raw_fields.len());
    let mut bad_ptrs = Vec::new();
    for (idx, item) in raw_fields.iter().enumerate() {
        let m = item.as_object().ok_or_else(|| {
            SchemaError::new(
                source,
                "STRUCT_FIELD",
                format!("fields[{idx}] must be a mapping"),
            )
        })?;
        let fname = req_str(source, m, "name")?;
        let ty_str = req_str(source, m, "type")?;
        if looks_like_raw_pointer(&ty_str) {
            bad_ptrs.push(format!("{fname}: {ty_str}"));
            continue;
        }
        let ty = ScalarType::parse(&ty_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "STRUCT_FIELD_TYPE",
                format!("fields[{idx}] `{fname}` has unsupported POD type `{ty_str}`"),
            )
        })?;
        let count = opt_u32(source, m, "count")?.unwrap_or(1) as usize;
        fields.push(PodField {
            name: fname,
            ty,
            count,
            doc: opt_str(m, "doc"),
        });
    }
    Ok((fields, bad_ptrs))
}

fn decode_persistence(
    source: &str,
    obj: &Map<String, Value>,
) -> Result<PersistenceSchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let c_type = opt_str(obj, "c_type").unwrap_or_else(|| format!("{name}_t"));
    let magic = opt_u32(source, obj, "magic")?.ok_or_else(|| {
        SchemaError::new(
            source,
            "PERSIST_MAGIC",
            "persistence schema requires `magic`",
        )
    })?;
    let version = opt_u32(source, obj, "version")?.unwrap_or(1);
    let endian = match opt_str(obj, "endian")
        .unwrap_or_else(|| "little".to_string())
        .to_ascii_lowercase()
        .as_str()
    {
        "little" | "le" => Endian::Little,
        "big" | "be" => Endian::Big,
        other => {
            return Err(SchemaError::new(
                source,
                "PERSIST_ENDIAN",
                format!("unsupported endian `{other}`"),
            ));
        }
    };
    let max_bytes = opt_u32(source, obj, "max_bytes")?.map(|v| v as usize);
    let exact_bytes = opt_u32(source, obj, "exact_bytes")?.map(|v| v as usize);
    let board_holdup_ms = opt_u32(source, obj, "board_holdup_ms")?;
    let page_size_bytes = opt_u32(source, obj, "page_size_bytes")?.map(|v| v as usize);
    let page_write_ms = opt_u32(source, obj, "page_write_ms")?;

    let (fields, raw_pointer_fields) = decode_pod_fields(source, obj)?;

    let mut golden_vectors = Vec::new();
    if let Some(arr) = obj.get("golden_vectors").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let gm = item.as_object().ok_or_else(|| {
                SchemaError::new(
                    source,
                    "PERSIST_GOLDEN",
                    format!("golden_vectors[{idx}] must be a mapping"),
                )
            })?;
            let gname = req_str(source, gm, "name")?;
            let auto_crc32_field = opt_str(gm, "auto_crc32_field");
            let mut values = BTreeMap::new();
            if let Some(vm) = gm.get("values").and_then(Value::as_object) {
                for (k, v) in vm {
                    let gv = match v {
                        Value::Number(n) => {
                            if let Some(u) = n.as_u64() {
                                GoldenValue::Uint(u)
                            } else if let Some(i) = n.as_i64() {
                                GoldenValue::Int(i)
                            } else {
                                return Err(SchemaError::new(
                                    source,
                                    "PERSIST_GOLDEN_VAL",
                                    format!("golden_vectors[{idx}].values.{k} must be integer"),
                                ));
                            }
                        }
                        Value::Array(a) => {
                            let mut nums = Vec::with_capacity(a.len());
                            for elem in a {
                                let n = elem.as_i64().ok_or_else(|| {
                                    SchemaError::new(
                                        source,
                                        "PERSIST_GOLDEN_VAL",
                                        format!("golden_vectors[{idx}].values.{k} array elements must be integer"),
                                    )
                                })?;
                                nums.push(n);
                            }
                            GoldenValue::Array(nums)
                        }
                        _ => {
                            return Err(SchemaError::new(
                                source,
                                "PERSIST_GOLDEN_VAL",
                                format!("golden_vectors[{idx}].values.{k} unsupported value"),
                            ));
                        }
                    };
                    values.insert(k.clone(), gv);
                }
            }
            golden_vectors.push(GoldenVector {
                name: gname,
                values,
                auto_crc32_field,
            });
        }
    }

    Ok(PersistenceSchema {
        name,
        c_type,
        magic,
        version,
        endian,
        max_bytes,
        exact_bytes,
        board_holdup_ms,
        page_size_bytes,
        page_write_ms,
        fields,
        raw_pointer_fields,
        golden_vectors,
    })
}

fn decode_ipc(source: &str, obj: &Map<String, Value>) -> Result<IpcPodSchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let c_type = opt_str(obj, "c_type").unwrap_or_else(|| format!("{name}_msg_t"));
    let schema_version = opt_u32(source, obj, "schema_version")?.unwrap_or(1);
    let ring_capacity = opt_u32(source, obj, "ring_capacity")?.ok_or_else(|| {
        SchemaError::new(
            source,
            "IPC_RING",
            "ipc_pod schema requires `ring_capacity`",
        )
    })? as usize;
    let cache_line_bytes = opt_u32(source, obj, "cache_line_bytes")?.map(|v| v as usize);
    let max_bytes = opt_u32(source, obj, "max_bytes")?.map(|v| v as usize);
    let (fields, raw_pointer_fields) = decode_pod_fields(source, obj)?;

    Ok(IpcPodSchema {
        name,
        c_type,
        schema_version,
        ring_capacity,
        cache_line_bytes,
        max_bytes,
        fields,
        raw_pointer_fields,
    })
}

fn decode_mod_abi(source: &str, obj: &Map<String, Value>) -> Result<ModAbiSchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let magic = opt_u32(source, obj, "magic")?.ok_or_else(|| {
        SchemaError::new(source, "MOD_ABI_MAGIC", "mod_abi schema requires `magic`")
    })?;
    let abi_major = opt_u32(source, obj, "abi_major")?.unwrap_or(1) as u16;
    let abi_minor = opt_u32(source, obj, "abi_minor")?.unwrap_or(0) as u16;
    let fixed_addr = opt_u32(source, obj, "fixed_addr")?;

    let mut capabilities = Vec::new();
    if let Some(arr) = obj.get("capabilities").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let cm = item.as_object().ok_or_else(|| {
                SchemaError::new(
                    source,
                    "MOD_ABI_CAP",
                    format!("capabilities[{idx}] must be a mapping"),
                )
            })?;
            capabilities.push(AbiCapability {
                name: req_str(source, cm, "name")?,
                bit: opt_u32(source, cm, "bit")?.ok_or_else(|| {
                    SchemaError::new(source, "MOD_ABI_CAP", "capability requires `bit`")
                })? as u8,
                doc: opt_str(cm, "doc"),
            });
        }
    }

    let raw_methods = obj
        .get("methods")
        .and_then(Value::as_array)
        .ok_or_else(|| SchemaError::new(source, "MOD_ABI_METHODS", "missing `methods` array"))?;
    let mut methods = Vec::with_capacity(raw_methods.len());
    for (idx, item) in raw_methods.iter().enumerate() {
        let mm = item.as_object().ok_or_else(|| {
            SchemaError::new(
                source,
                "MOD_ABI_METHOD",
                format!("methods[{idx}] must be a mapping"),
            )
        })?;
        let slot = opt_u32(source, mm, "slot")?.unwrap_or(idx as u32);
        let mname = req_str(source, mm, "name")?;
        let ret_str = opt_str(mm, "ret").unwrap_or_else(|| "i32".to_string());
        let ret = ScalarType::parse(&ret_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "MOD_ABI_RET",
                format!("methods[{idx}] `{mname}` unsupported return type `{ret_str}`"),
            )
        })?;
        let required_caps = mm
            .get("required_caps")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let mut params = Vec::new();
        if let Some(parr) = mm.get("params").and_then(Value::as_array) {
            for (pidx, pitem) in parr.iter().enumerate() {
                let pm = pitem.as_object().ok_or_else(|| {
                    SchemaError::new(
                        source,
                        "MOD_ABI_PARAM",
                        format!("methods[{idx}].params[{pidx}] must be a mapping"),
                    )
                })?;
                let pname = req_str(source, pm, "name")?;
                let ptype_str = req_str(source, pm, "type")?;
                let ty = match ptype_str.as_str() {
                    "const_buf_ptr" => AbiParamType::ConstBufPtr,
                    "mut_buf_ptr" => AbiParamType::MutBufPtr,
                    "const_pod_ptr" => AbiParamType::PodStructPtr {
                        c_type: req_str(source, pm, "pod_type")?,
                        mutable: false,
                    },
                    "mut_pod_ptr" => AbiParamType::PodStructPtr {
                        c_type: req_str(source, pm, "pod_type")?,
                        mutable: true,
                    },
                    other => {
                        if let Some(sc) = ScalarType::parse(other) {
                            AbiParamType::Scalar(sc)
                        } else if looks_like_raw_pointer(other) {
                            AbiParamType::ForbiddenRawPtr(other.to_string())
                        } else {
                            return Err(SchemaError::new(
                                source,
                                "MOD_ABI_PARAM_TYPE",
                                format!(
                                    "methods[{idx}].params[{pidx}] `{pname}` unsupported type `{other}`"
                                ),
                            ));
                        }
                    }
                };
                params.push(AbiParam {
                    name: pname,
                    ty,
                    len_param: opt_str(pm, "len_param"),
                });
            }
        }

        methods.push(AbiMethod {
            slot,
            name: mname,
            ret,
            required_caps,
            params,
            doc: opt_str(mm, "doc"),
        });
    }

    Ok(ModAbiSchema {
        name,
        magic,
        abi_major,
        abi_minor,
        fixed_addr,
        capabilities,
        methods,
    })
}

fn decode_edge_698(
    source: &str,
    obj: &Map<String, Value>,
) -> Result<Edge698RegistrySchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let prefix = opt_str(obj, "prefix").unwrap_or_else(|| name.clone());
    let schema_version = opt_u32(source, obj, "schema_version")?.unwrap_or(1);

    let raw_objs = obj
        .get("objects")
        .and_then(Value::as_array)
        .ok_or_else(|| SchemaError::new(source, "EDGE698_OBJECTS", "missing `objects` array"))?;

    let mut objects = Vec::with_capacity(raw_objs.len());
    for (idx, item) in raw_objs.iter().enumerate() {
        let m = item.as_object().ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE698_OBJECT",
                format!("objects[{idx}] must be a mapping"),
            )
        })?;
        let oi_u32 = opt_u32(source, m, "oi")?.ok_or_else(|| {
            SchemaError::new(source, "EDGE698_OI", format!("objects[{idx}] missing `oi`"))
        })?;
        let oi = u16::try_from(oi_u32).map_err(|_| {
            SchemaError::new(
                source,
                "EDGE698_OI",
                format!("objects[{idx}] oi 0x{oi_u32:X} overflows uint16_t"),
            )
        })?;
        let class_u32 = opt_u32(source, m, "class_id")?.ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE698_CLASS_ID",
                format!("objects[{idx}] missing `class_id`"),
            )
        })?;
        let class_id = u8::try_from(class_u32).map_err(|_| {
            SchemaError::new(
                source,
                "EDGE698_CLASS_ID",
                format!("objects[{idx}] class_id {class_u32} overflows uint8_t"),
            )
        })?;
        let obj_name = req_str(source, m, "name")?;
        let scope_str = req_str(source, m, "scope")?;
        let scope = Edge698Scope::parse(&scope_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE698_SCOPE",
                format!(
                    "objects[{idx}] invalid scope `{scope_str}` (expected SHARED, PER_METER, or SINGLETON)"
                ),
            )
        })?;
        let tier_str = req_str(source, m, "tier")?;
        let tier = Edge698Tier::parse(&tier_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE698_TIER",
                format!(
                    "objects[{idx}] invalid tier `{tier_str}` (expected REQUIRED_REAL, HW_GATED, or NOT_APPLICABLE_DAR5)"
                ),
            )
        })?;

        let attr_mask = parse_u8_array(source, m, "attr_mask", idx)?;
        let method_mask = parse_u8_array(source, m, "method_mask", idx)?;
        let param_whitelist = m
            .get("param_whitelist")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let acl = if let Some(acl_val) = m.get("acl") {
            let am = acl_val.as_object().ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE698_ACL",
                    format!("objects[{idx}].acl must be a mapping"),
                )
            })?;
            let exclude = am.get("exclude").and_then(Value::as_bool).unwrap_or(false);
            let mut attrs = Vec::new();
            if let Some(a_arr) = am.get("attrs").and_then(Value::as_array) {
                for (aidx, aitem) in a_arr.iter().enumerate() {
                    let item_m = aitem.as_object().ok_or_else(|| {
                        SchemaError::new(
                            source,
                            "EDGE698_ACL_ATTR",
                            format!("objects[{idx}].acl.attrs[{aidx}] must be a mapping"),
                        )
                    })?;
                    let id_u32 = opt_u32(source, item_m, "id")?.ok_or_else(|| {
                        SchemaError::new(
                            source,
                            "EDGE698_ACL_ATTR",
                            format!("objects[{idx}].acl.attrs[{aidx}] missing `id`"),
                        )
                    })?;
                    let id = u8::try_from(id_u32).map_err(|_| {
                        SchemaError::new(
                            source,
                            "EDGE698_ACL_ATTR",
                            format!(
                                "objects[{idx}].acl.attrs[{aidx}] id {id_u32} overflows uint8_t"
                            ),
                        )
                    })?;
                    let rights_str = req_str(source, item_m, "rights")?;
                    let rights = AclRights::parse(&rights_str).ok_or_else(|| {
                        SchemaError::new(
                            source,
                            "EDGE698_ACL_RIGHTS",
                            format!(
                                "objects[{idx}].acl.attrs[{aidx}] invalid rights `{rights_str}` (expected NONE, R, W, RW)"
                            ),
                        )
                    })?;
                    attrs.push(AclAttr { id, rights });
                }
            }
            let methods = parse_u8_array(source, am, "methods", idx)?;
            Edge698Acl {
                exclude,
                attrs,
                methods,
            }
        } else {
            Edge698Acl::default()
        };

        objects.push(Edge698Object {
            oi,
            class_id,
            name: obj_name,
            scope,
            tier,
            attr_mask,
            method_mask,
            read_fn: opt_str(m, "read_fn"),
            write_fn: opt_str(m, "write_fn"),
            method_fn: opt_str(m, "method_fn"),
            read_axdr: opt_str(m, "read_axdr"),
            write_axdr: opt_str(m, "write_axdr"),
            action_axdr: opt_str(m, "action_axdr"),
            param_whitelist,
            acl,
            doc: opt_str(m, "doc"),
        });
    }

    Ok(Edge698RegistrySchema {
        name,
        prefix,
        schema_version,
        objects,
    })
}

fn parse_u8_array(
    source: &str,
    m: &Map<String, Value>,
    key: &str,
    obj_idx: usize,
) -> Result<Vec<u8>, SchemaError> {
    let Some(val) = m.get(key) else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let arr = val.as_array().ok_or_else(|| {
        SchemaError::new(
            source,
            "EDGE698_ID_LIST",
            format!("objects[{obj_idx}].{key} must be an array of integers 0..=255"),
        )
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for elem in arr {
        let v = parse_u32_val(source, key, elem)?;
        let b = u8::try_from(v).map_err(|_| {
            SchemaError::new(
                source,
                "EDGE698_ID_RANGE",
                format!("objects[{obj_idx}].{key} id {v} out of uint8_t range 0..=255"),
            )
        })?;
        out.push(b);
    }
    Ok(out)
}

fn decode_edge_point(
    source: &str,
    obj: &Map<String, Value>,
) -> Result<EdgePointMappingSchema, SchemaError> {
    let name = req_str(source, obj, "name")?;
    let prefix = opt_str(obj, "prefix").unwrap_or_else(|| name.clone());
    let proto_str = req_str(source, obj, "protocol")?;
    let protocol = EdgePointProtocol::parse(&proto_str).ok_or_else(|| {
        SchemaError::new(
            source,
            "EDGE_PT_PROTOCOL",
            format!(
                "unknown protocol `{proto_str}` (expected modbus, iec104, iec61850_mms, or zc_topic)"
            ),
        )
    })?;
    let schema_version = opt_u32(source, obj, "schema_version")?.unwrap_or(1);

    let raw_pts = obj
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| SchemaError::new(source, "EDGE_PT_POINTS", "missing `points` array"))?;

    let mut points = Vec::with_capacity(raw_pts.len());
    for (idx, item) in raw_pts.iter().enumerate() {
        let m = item.as_object().ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE_PT_ENTRY",
                format!("points[{idx}] must be a mapping"),
            )
        })?;
        let handle = opt_u32(source, m, "handle")?.ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE_PT_HANDLE",
                format!("points[{idx}] missing `handle`"),
            )
        })?;
        let pt_name = req_str(source, m, "name")?;
        let vt_str = req_str(source, m, "value_type")?;
        let value_type = EdgeValueType::parse(&vt_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE_PT_VALUE_TYPE",
                format!(
                    "points[{idx}] invalid value_type `{vt_str}` (expected F64, I64, U64, BOOL)"
                ),
            )
        })?;
        let acc_str = req_str(source, m, "access")?;
        let access = EdgeAccess::parse(&acc_str).ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE_PT_ACCESS",
                format!("points[{idx}] invalid access `{acc_str}` (expected RO, WO, RW, CONTROL)"),
            )
        })?;
        let scale = opt_f64(source, m, "scale")?.unwrap_or(1.0);
        let offset = opt_f64(source, m, "offset")?.unwrap_or(0.0);
        let deadband = opt_f64(source, m, "deadband")?.unwrap_or(0.0);

        let addr_m = m.get("address").and_then(Value::as_object).ok_or_else(|| {
            SchemaError::new(
                source,
                "EDGE_PT_ADDR",
                format!("points[{idx}] missing `address` mapping"),
            )
        })?;
        let address = decode_point_address(source, protocol, addr_m, idx)?;

        let forbidden_raw_addr = m
            .get("ram_addr")
            .or_else(|| m.get("raw_ptr"))
            .or_else(|| m.get("mem_addr"))
            .or_else(|| addr_m.get("ram_addr"))
            .or_else(|| addr_m.get("raw_ptr"))
            .map(value_to_c_expr);

        points.push(EdgePointEntry {
            handle,
            name: pt_name,
            value_type,
            access,
            scale,
            offset,
            deadband,
            address,
            control_route: opt_str(m, "control_route"),
            doc: opt_str(m, "doc"),
            forbidden_raw_addr,
        });
    }

    Ok(EdgePointMappingSchema {
        name,
        prefix,
        protocol,
        schema_version,
        points,
    })
}

fn decode_point_address(
    source: &str,
    protocol: EdgePointProtocol,
    m: &Map<String, Value>,
    idx: usize,
) -> Result<PointAddress, SchemaError> {
    match protocol {
        EdgePointProtocol::Modbus => {
            let unit_id = u8::try_from(opt_u32(source, m, "unit_id")?.ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address missing `unit_id`"),
                )
            })?)
            .map_err(|_| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address unit_id overflows u8"),
                )
            })?;
            let fc = u8::try_from(opt_u32(source, m, "fc")?.ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address missing `fc`"),
                )
            })?)
            .map_err(|_| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address fc overflows u8"),
                )
            })?;
            let addr = u16::try_from(opt_u32(source, m, "addr")?.ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address missing `addr`"),
                )
            })?)
            .map_err(|_| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address addr overflows u16"),
                )
            })?;
            let reg_str = req_str(source, m, "reg_type")?;
            let reg_type = ModbusRegType::parse(&reg_str).ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address invalid reg_type `{reg_str}`"),
                )
            })?;
            let count = u16::try_from(opt_u32(source, m, "count")?.unwrap_or(1)).map_err(|_| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address count overflows u16"),
                )
            })?;
            Ok(PointAddress::Modbus {
                unit_id,
                fc,
                addr,
                reg_type,
                count,
            })
        }
        EdgePointProtocol::Iec104 => {
            let ioa = opt_u32(source, m, "ioa")?.ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address missing `ioa`"),
                )
            })?;
            let asdu_type = u8::try_from(opt_u32(source, m, "asdu_type")?.ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address missing `asdu_type`"),
                )
            })?)
            .map_err(|_| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address asdu_type overflows u8"),
                )
            })?;
            let sbo = m.get("sbo").and_then(Value::as_bool).unwrap_or(false);
            Ok(PointAddress::Iec104 {
                ioa,
                asdu_type,
                sbo,
            })
        }
        EdgePointProtocol::Iec61850Mms => {
            let mms_ref = req_str(source, m, "mms_ref")?;
            Ok(PointAddress::Iec61850Mms { mms_ref })
        }
        EdgePointProtocol::ZcTopic => {
            let topic_id = opt_u32(source, m, "topic_id")?.ok_or_else(|| {
                SchemaError::new(
                    source,
                    "EDGE_PT_ADDR",
                    format!("points[{idx}].address missing `topic_id`"),
                )
            })?;
            let latest_wins = m
                .get("latest_wins")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            Ok(PointAddress::ZcTopic {
                topic_id,
                latest_wins,
            })
        }
    }
}

fn opt_f64(source: &str, m: &Map<String, Value>, key: &str) -> Result<Option<f64>, SchemaError> {
    let Some(v) = m.get(key) else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    match v {
        Value::Number(n) => n.as_f64().map(Some).ok_or_else(|| {
            SchemaError::new(source, "SCHEMA_F64", format!("field `{key}` invalid float"))
        }),
        Value::String(s) => {
            let low = s.trim().to_ascii_lowercase();
            match low.as_str() {
                "nan" | ".nan" | "+nan" | "-nan" => Ok(Some(f64::NAN)),
                "inf" | "+inf" | ".inf" | "+.inf" | "infinity" => Ok(Some(f64::INFINITY)),
                "-inf" | "-.inf" | "-infinity" => Ok(Some(f64::NEG_INFINITY)),
                _ => low.parse::<f64>().map(Some).map_err(|_| {
                    SchemaError::new(
                        source,
                        "SCHEMA_F64",
                        format!("field `{key}` value `{s}` is not a valid float"),
                    )
                }),
            }
        }
        _ => Err(SchemaError::new(
            source,
            "SCHEMA_F64",
            format!("field `{key}` expected float number"),
        )),
    }
}

fn req_str(source: &str, m: &Map<String, Value>, key: &str) -> Result<String, SchemaError> {
    opt_str(m, key).ok_or_else(|| {
        SchemaError::new(
            source,
            "SCHEMA_REQUIRED_FIELD",
            format!("missing required string field `{key}`"),
        )
    })
}

fn opt_str(m: &Map<String, Value>, key: &str) -> Option<String> {
    m.get(key).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn opt_u32(source: &str, m: &Map<String, Value>, key: &str) -> Result<Option<u32>, SchemaError> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(parse_u32_val(source, key, v)?)),
    }
}

fn opt_i32(source: &str, m: &Map<String, Value>, key: &str) -> Result<Option<i32>, SchemaError> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .map(Some)
            .ok_or_else(|| {
                SchemaError::new(
                    source,
                    "SCHEMA_I32",
                    format!("field `{key}` integer `{n}` out of i32 range"),
                )
            }),
        Some(Value::String(s)) => {
            let text = s.trim().replace('_', "");
            let (negative, digits) = match text.strip_prefix('-') {
                Some(rest) => (true, rest.to_string()),
                None => (false, text),
            };
            let digits = digits.trim_end_matches(['u', 'U']);
            let parsed = if let Some(hex) = digits
                .strip_prefix("0x")
                .or_else(|| digits.strip_prefix("0X"))
            {
                i64::from_str_radix(hex, 16)
            } else {
                digits.parse::<i64>()
            };
            parsed
                .ok()
                .map(|v| if negative { -v } else { v })
                .and_then(|v| i32::try_from(v).ok())
                .map(Some)
                .ok_or_else(|| {
                    SchemaError::new(
                        source,
                        "SCHEMA_I32",
                        format!("field `{key}` value `{s}` is not a valid i32"),
                    )
                })
        }
        _ => Err(SchemaError::new(
            source,
            "SCHEMA_I32",
            format!("field `{key}` expected i32 integer"),
        )),
    }
}

fn parse_u32_val(source: &str, field: &str, v: &Value) -> Result<u32, SchemaError> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|u| u32::try_from(u).ok())
            .ok_or_else(|| {
                SchemaError::new(
                    source,
                    "SCHEMA_U32",
                    format!("field `{field}` integer `{n}` out of u32 range"),
                )
            }),
        Value::String(s) => {
            let t = s.trim().trim_end_matches(['u', 'U']).replace('_', "");
            let parsed = if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                u32::from_str_radix(hex, 16)
            } else {
                t.parse::<u32>()
            };
            parsed.map_err(|_| {
                SchemaError::new(
                    source,
                    "SCHEMA_U32",
                    format!("field `{field}` value `{s}` is not a valid u32"),
                )
            })
        }
        _ => Err(SchemaError::new(
            source,
            "SCHEMA_U32",
            format!("field `{field}` expected u32 integer"),
        )),
    }
}

fn value_to_c_expr(v: &Value) -> String {
    match v {
        Value::Number(n) => format!("{n}u"),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "1u" } else { "0u" }.to_string(),
        _ => "0u".to_string(),
    }
}

/// Filesystem schema reader supporting individual files and recursive directories in sorted order.
pub struct FsSchemaReader {
    pub inputs: Vec<PathBuf>,
}

impl FsSchemaReader {
    pub fn new(inputs: Vec<PathBuf>) -> Self {
        Self { inputs }
    }

    /// Load one schema root per module, tagging every document with its owner.
    ///
    /// Files are collected per root so a root boundary is explicit; a file that
    /// appears under two module roots is rejected instead of being merged twice.
    pub fn load_modules(roots: &[(String, PathBuf)]) -> Result<Vec<LoadedSchema>, SchemaError> {
        if roots.is_empty() {
            return Err(SchemaError::new(
                "<modules>",
                "NO_MODULE_ROOTS",
                "at least one --module <name>=<path> is required",
            ));
        }

        let mut seen_modules = std::collections::BTreeSet::new();
        for (name, _) in roots {
            if !seen_modules.insert(name.clone()) {
                return Err(SchemaError::new(
                    name,
                    "MODULE_DUPLICATE_NAME",
                    format!("module `{name}` is declared more than once"),
                ));
            }
        }

        let mut owners: BTreeMap<PathBuf, String> = BTreeMap::new();
        let mut loaded = Vec::new();
        for (module, root) in roots {
            let mut files = Vec::new();
            collect_schema_files(root, &mut files)?;
            files.sort();
            files.dedup();
            for file in files {
                let canonical = file.canonicalize().unwrap_or_else(|_| file.clone());
                if let Some(previous) = owners.insert(canonical, module.clone()) {
                    return Err(SchemaError::new(
                        file.to_string_lossy(),
                        "MODULE_OVERLAP",
                        format!(
                            "schema file is owned by both module `{previous}` and module `{module}`"
                        ),
                    ));
                }
                let label = file.to_string_lossy().replace('\\', "/");
                let raw = fs::read_to_string(&file).map_err(|e| {
                    SchemaError::new(&label, "IO_READ", format!("cannot read file: {e}"))
                })?;
                let document = parse_schema_str(&label, &raw).map_err(|mut e| {
                    e.source = format!("{module}:{}", e.source);
                    e
                })?;
                loaded.push(LoadedSchema {
                    source: label,
                    module: Some(module.clone()),
                    document,
                });
            }
        }
        Ok(loaded)
    }
}

impl SchemaReader for FsSchemaReader {
    fn load_schemas(&self) -> Result<Vec<LoadedSchema>, SchemaError> {
        let mut files = Vec::new();
        for inp in &self.inputs {
            collect_schema_files(inp, &mut files)?;
        }
        files.sort();
        files.dedup();
        if files.is_empty() {
            return Err(SchemaError::new(
                "<inputs>",
                "NO_SCHEMA_FILES",
                "no .yaml/.yml/.toml/.json schema files found",
            ));
        }

        let mut loaded = Vec::with_capacity(files.len());
        for f in files {
            let label = f.to_string_lossy().replace('\\', "/");
            let raw = fs::read_to_string(&f).map_err(|e| {
                SchemaError::new(&label, "IO_READ", format!("cannot read file: {e}"))
            })?;
            let document = parse_schema_str(&label, &raw)?;
            loaded.push(LoadedSchema {
                source: label,
                module: None,
                document,
            });
        }
        Ok(loaded)
    }
}

pub fn collect_schema_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), SchemaError> {
    if !path.exists() {
        return Err(SchemaError::new(
            path.to_string_lossy(),
            "IO_NOT_FOUND",
            "input path does not exist",
        ));
    }
    if path.is_file() {
        out.push(path.to_path_buf());
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(path)
        .map_err(|e| {
            SchemaError::new(
                path.to_string_lossy(),
                "IO_READ_DIR",
                format!("cannot list directory: {e}"),
            )
        })?
        .filter_map(|e| e.ok().map(|de| de.path()))
        .collect();
    entries.sort();
    for entry in entries {
        if entry.is_dir() {
            collect_schema_files(&entry, out)?;
        } else if is_schema_ext(&entry) {
            out.push(entry);
        }
    }
    Ok(())
}

fn is_schema_ext(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("yaml" | "yml" | "toml" | "json")
    )
}

/// Filesystem artifact store anchored at a target output directory.
pub struct FsArtifactStore {
    pub out_dir: PathBuf,
}

impl FsArtifactStore {
    pub fn new(out_dir: PathBuf) -> Self {
        Self { out_dir }
    }
}

impl ArtifactStore for FsArtifactStore {
    fn read_existing(&self, rel: &Path) -> Result<Option<String>, SchemaError> {
        let full = self.out_dir.join(rel);
        if !full.exists() {
            return Ok(None);
        }
        let content = fs::read_to_string(&full).map_err(|e| {
            SchemaError::new(
                full.to_string_lossy(),
                "IO_READ",
                format!("cannot read existing artifact: {e}"),
            )
        })?;
        Ok(Some(content))
    }

    fn write_artifact(&self, artifact: &GeneratedArtifact) -> Result<(), SchemaError> {
        let full = self.out_dir.join(&artifact.relative_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                SchemaError::new(
                    parent.to_string_lossy(),
                    "IO_MKDIR",
                    format!("cannot create output directory: {e}"),
                )
            })?;
        }
        let normalized = artifact.content.replace("\r\n", "\n");
        fs::write(&full, normalized).map_err(|e| {
            SchemaError::new(
                full.to_string_lossy(),
                "IO_WRITE",
                format!("cannot write generated artifact: {e}"),
            )
        })
    }

    fn list_existing_files(&self) -> Result<Vec<PathBuf>, SchemaError> {
        if !self.out_dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        list_rel_recursive(&self.out_dir, &self.out_dir, &mut out)?;
        out.sort();
        Ok(out)
    }
}

fn list_rel_recursive(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), SchemaError> {
    let entries = fs::read_dir(dir).map_err(|e| {
        SchemaError::new(
            dir.to_string_lossy(),
            "IO_READ_DIR",
            format!("cannot read output directory: {e}"),
        )
    })?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            list_rel_recursive(root, &p, out)?;
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}
