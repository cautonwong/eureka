use serde::Serialize;

use crate::domain::document::SchemaDocument;
use crate::domain::edge_698::Edge698Counts;
use crate::domain::edge_point::EdgePointStats;
use crate::domain::protocol::SoaRomAccounting;
use crate::domain::types::ComputedStructLayout;
use crate::ports::LoadedSchema;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SchemaInspection {
    Protocol {
        source: String,
        name: String,
        protocol: String,
        accounting: SoaRomAccounting,
    },
    Persistence {
        source: String,
        name: String,
        c_type: String,
        magic: String,
        version: u32,
        layout: ComputedStructLayout,
        max_bytes: Option<usize>,
        worst_case_write_ms: Option<u32>,
        board_holdup_ms: Option<u32>,
        golden_vectors: usize,
    },
    IpcPod {
        source: String,
        name: String,
        c_type: String,
        ring_capacity: usize,
        ring_sram_bytes: usize,
        layout: ComputedStructLayout,
    },
    ModAbi {
        source: String,
        name: String,
        magic: String,
        abi_major: u16,
        abi_minor: u16,
        fixed_addr: Option<String>,
        entry_count: usize,
        capability_count: usize,
        structural_crc32: String,
    },
    Edge698Registry {
        source: String,
        name: String,
        prefix: String,
        counts: Edge698Counts,
    },
    EdgePointMapping {
        source: String,
        name: String,
        prefix: String,
        protocol: String,
        stats: EdgePointStats,
    },
    ParameterTable {
        source: String,
        name: String,
        prefix: String,
        role: String,
        merge: String,
        range_rows: usize,
        id_count: u64,
        overridable_rows: usize,
        default_rows: usize,
        init_ranges: usize,
    },
}

pub fn inspect_schemas(schemas: &[LoadedSchema]) -> Vec<SchemaInspection> {
    schemas
        .iter()
        .map(|loaded| match &loaded.document {
            SchemaDocument::Protocol(p) => SchemaInspection::Protocol {
                source: loaded.display_source(),
                name: p.name.clone(),
                protocol: p.protocol.as_str().to_string(),
                accounting: p.rom_accounting(),
            },
            SchemaDocument::Persistence(p) => SchemaInspection::Persistence {
                source: loaded.display_source(),
                name: p.name.clone(),
                c_type: p.c_type.clone(),
                magic: format!("0x{:08X}", p.magic),
                version: p.version,
                layout: p.layout(),
                max_bytes: p.max_bytes,
                worst_case_write_ms: p.worst_case_write_ms(),
                board_holdup_ms: p.board_holdup_ms,
                golden_vectors: p.golden_vectors.len(),
            },
            SchemaDocument::IpcPod(p) => SchemaInspection::IpcPod {
                source: loaded.display_source(),
                name: p.name.clone(),
                c_type: p.c_type.clone(),
                ring_capacity: p.ring_capacity,
                ring_sram_bytes: p.ring_sram_bytes(),
                layout: p.layout(),
            },
            SchemaDocument::ModAbi(m) => SchemaInspection::ModAbi {
                source: loaded.display_source(),
                name: m.name.clone(),
                magic: format!("0x{:08X}", m.magic),
                abi_major: m.abi_major,
                abi_minor: m.abi_minor,
                fixed_addr: m.fixed_addr.map(|a| format!("0x{a:08X}")),
                entry_count: m.methods.len(),
                capability_count: m.capabilities.len(),
                structural_crc32: format!("0x{:08X}", m.structural_crc32()),
            },
            SchemaDocument::Edge698Registry(r) => SchemaInspection::Edge698Registry {
                source: loaded.display_source(),
                name: r.name.clone(),
                prefix: r.prefix.clone(),
                counts: r.counts(),
            },
            SchemaDocument::EdgePointMapping(m) => SchemaInspection::EdgePointMapping {
                source: loaded.display_source(),
                name: m.name.clone(),
                prefix: m.prefix.clone(),
                protocol: m.protocol.as_str().to_string(),
                stats: m.stats(),
            },
            SchemaDocument::ParameterTable(p) => SchemaInspection::ParameterTable {
                source: loaded.display_source(),
                name: p.name.clone(),
                prefix: p.prefix.clone(),
                role: p.role.as_str().to_string(),
                merge: p.merge.as_str().to_string(),
                range_rows: p.entries.len(),
                id_count: p.id_count(),
                overridable_rows: p.entries.iter().filter(|e| e.overridable).count(),
                default_rows: p
                    .entries
                    .iter()
                    .filter(|e| e.default_symbol.is_some())
                    .count(),
                init_ranges: p.init_direct.len(),
            },
        })
        .collect()
}

pub fn format_inspection_text(items: &[SchemaInspection]) -> String {
    let mut out = String::new();
    for item in items {
        match item {
            SchemaInspection::Protocol {
                source,
                name,
                protocol,
                accounting,
            } => {
                out.push_str(&format!(
                    "[protocol/{protocol}] {name} ({source})\n  objects={} (simple={}, custom={}) | SoA Flash .rodata={} B ({} B keys + {} B meta = 10 B/obj) | RAM=0 B | est hand-written switch={}-{} B\n",
                    accounting.object_count,
                    accounting.simple_count,
                    accounting.custom_count,
                    accounting.soa_total_bytes,
                    accounting.keys_bytes,
                    accounting.meta_bytes,
                    accounting.estimated_switch_bytes_low,
                    accounting.estimated_switch_bytes_high,
                ));
            }
            SchemaInspection::Persistence {
                source,
                name,
                c_type,
                magic,
                version,
                layout,
                max_bytes,
                worst_case_write_ms,
                board_holdup_ms,
                golden_vectors,
            } => {
                out.push_str(&format!(
                    "[persistence] {name} -> {c_type} ({source})\n  magic={magic} ver={version} sizeof={} B align={} B trailing_pad={} B max_bytes={:?} write_ms={:?}/{:?} golden={golden_vectors}\n",
                    layout.size,
                    layout.align,
                    layout.trailing_padding,
                    max_bytes,
                    worst_case_write_ms,
                    board_holdup_ms,
                ));
            }
            SchemaInspection::IpcPod {
                source,
                name,
                c_type,
                ring_capacity,
                ring_sram_bytes,
                layout,
            } => {
                out.push_str(&format!(
                    "[ipc_pod] {name} -> {c_type} ({source})\n  sizeof={} B align={} B ring_capacity={ring_capacity} total_sram={ring_sram_bytes} B\n",
                    layout.size, layout.align,
                ));
            }
            SchemaInspection::ModAbi {
                source,
                name,
                magic,
                abi_major,
                abi_minor,
                fixed_addr,
                entry_count,
                capability_count,
                structural_crc32,
            } => {
                out.push_str(&format!(
                    "[mod_abi] {name} ({source})\n  magic={magic} v{abi_major}.{abi_minor} entries={entry_count} caps={capability_count} crc32={structural_crc32} fixed_addr={fixed_addr:?}\n",
                ));
            }
            SchemaInspection::Edge698Registry {
                source,
                name,
                prefix,
                counts,
            } => {
                out.push_str(&format!(
                    "[edge_698_registry] {name} (prefix={prefix}, {source})\n  objects={} acl_objects={} param_ois={} acl_axdr_bytes={} B tiers=(real={}, hw_gated={}, na={}) dedup=(attrs={}, methods={})\n",
                    counts.object_rows,
                    counts.acl_objects,
                    counts.param_ois_count,
                    counts.acl_encoded_bytes,
                    counts.tier_required_real_count,
                    counts.tier_hw_gated_count,
                    counts.tier_not_applicable_count,
                    counts.dedup_attr_tables,
                    counts.dedup_method_tables,
                ));
            }
            SchemaInspection::EdgePointMapping {
                source,
                name,
                prefix,
                protocol,
                stats,
            } => {
                out.push_str(&format!(
                    "[edge_point_mapping/{protocol}] {name} (prefix={prefix}, {source})\n  points={} controls={} forward_keys={} B reverse_index={} B (pure .rodata, 0 mutable globals)\n",
                    stats.point_count,
                    stats.control_count,
                    stats.forward_keys_bytes,
                    stats.reverse_index_bytes,
                ));
            }
            SchemaInspection::ParameterTable {
                source,
                name,
                prefix,
                role,
                merge,
                range_rows,
                id_count,
                overridable_rows,
                default_rows,
                init_ranges,
            } => {
                out.push_str(&format!(
                    "[parameter_table/{role}] {name} (prefix={prefix}, merge={merge}, {source})\n  range_rows={range_rows} ids={id_count} overridable={overridable_rows} defaults={default_rows} init_ranges={init_ranges} (range-keyed .rodata, 0 mutable globals)\n",
                ));
            }
        }
    }
    out
}
