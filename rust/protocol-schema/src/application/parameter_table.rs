//! Profile + customer composition for `parameter_table` documents.
//!
//! A profile table is generated as-is when no fragment targets it. Each
//! customer fragment is merged before code generation so exactly one `const`
//! table is emitted per profile. The merge rule is declared by the fragment:
//! `append` is add-only, `override` may replace a whole base entry whose
//! `overridable` flag is set. Every conflict names both sources.

use std::collections::BTreeMap;

use crate::domain::document::SchemaDocument;
use crate::domain::error::SchemaError;
use crate::domain::parameter_table::{
    IdRange, ParameterEntry, ParameterLayout, ParameterMerge, ParameterRole, ParameterTableSchema,
};
use crate::ports::LoadedSchema;

/// A profile table after every customer fragment has been applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedParameterTable {
    pub table: ParameterTableSchema,
    /// Profile source first, then each fragment source in merge order.
    pub sources: Vec<String>,
}

struct Row {
    source: String,
    entry: ParameterEntry,
}

fn ids_label(range: IdRange) -> String {
    if range.first == range.last {
        format!("id 0x{:04X}", range.first)
    } else {
        format!("ids 0x{:04X}..0x{:04X}", range.first, range.last)
    }
}

/// Merge every customer fragment into its profile.
///
/// The returned map is keyed by the profile's index in `schemas`. Indices for
/// fragments are omitted on purpose: the merged profile is their only artifact.
pub fn compose_parameter_tables(
    schemas: &[LoadedSchema],
) -> Result<BTreeMap<usize, ComposedParameterTable>, SchemaError> {
    let mut profiles: BTreeMap<&str, (usize, &ParameterTableSchema)> = BTreeMap::new();
    for (idx, loaded) in schemas.iter().enumerate() {
        let SchemaDocument::ParameterTable(table) = &loaded.document else {
            continue;
        };
        if table.role != ParameterRole::Profile {
            continue;
        }
        if let Some((previous, _)) = profiles.insert(table.name.as_str(), (idx, table)) {
            return Err(SchemaError::new(
                loaded.display_source(),
                "PARAM_BASE_DUPLICATE",
                format!(
                    "parameter_table `{}` is defined by both `{}` and `{}`",
                    table.name,
                    schemas[previous].display_source(),
                    loaded.display_source()
                ),
            ));
        }
    }

    let mut legacy_owners: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, table) in profiles.values() {
        if let Some(previous) = legacy_owners.insert(table.legacy_symbol.as_str(), *idx) {
            return Err(SchemaError::new(
                schemas[*idx].display_source(),
                "PARAM_LEGACY_DUPLICATE",
                format!(
                    "parameter tables `{}` and `{}` both emit the legacy `{}[]` view; one translation unit cannot hold two",
                    schemas[previous].display_source(),
                    schemas[*idx].display_source(),
                    table.legacy_symbol
                ),
            ));
        }
    }

    let mut fragments: BTreeMap<usize, Vec<(usize, &ParameterTableSchema)>> = BTreeMap::new();
    for (idx, loaded) in schemas.iter().enumerate() {
        let SchemaDocument::ParameterTable(fragment) = &loaded.document else {
            continue;
        };
        if fragment.role != ParameterRole::Customer {
            continue;
        }
        let Some(target) = fragment.merges_into.as_deref() else {
            return Err(SchemaError::new(
                loaded.display_source(),
                "PARAM_FRAGMENT_TARGET",
                "customer fragment must set `merges_into` to the profile table name",
            ));
        };
        let Some((profile_idx, _)) = profiles.get(target) else {
            return Err(SchemaError::new(
                loaded.display_source(),
                "PARAM_FRAGMENT_BASE_MISSING",
                format!(
                    "customer fragment targets profile `{target}`, which is not part of this generation"
                ),
            ));
        };
        fragments
            .entry(*profile_idx)
            .or_default()
            .push((idx, fragment));
    }
    for group in fragments.values_mut() {
        group.sort_by_key(|(idx, _)| schemas[*idx].display_source());
    }

    let mut composed = BTreeMap::new();
    for (name, (profile_idx, profile)) in &profiles {
        let base_source = schemas[*profile_idx].display_source();
        let mut sources = vec![base_source.clone()];
        let mut rows: Vec<Row> = profile
            .entries
            .iter()
            .cloned()
            .map(|entry| Row {
                source: base_source.clone(),
                entry,
            })
            .collect();
        let mut init: Vec<(IdRange, String)> = profile
            .init_direct
            .iter()
            .copied()
            .map(|range| (range, base_source.clone()))
            .collect();

        if let Some(group) = fragments.get(profile_idx) {
            for (fragment_idx, fragment) in group {
                let fragment_source = schemas[*fragment_idx].display_source();
                sources.push(fragment_source.clone());
                for entry in fragment.sorted_entries() {
                    apply_entry(
                        &mut rows,
                        entry.clone(),
                        &fragment_source,
                        &base_source,
                        fragment.merge,
                    )?;
                }
                for range in &fragment.init_direct {
                    merge_init_range(&mut init, *range, &fragment_source)?;
                }
            }
        }

        // The tuple layout is looked up by binary search, so its rows are
        // sorted. The compact layout assigns `addr` as the prefix sum of the
        // hand-written table's declaration order, then sorts so lookup can
        // bisect on first_id; `addr` travels with its row.
        if profile.layout == ParameterLayout::Tuple {
            rows.sort_by_key(|row| (row.entry.range.first, row.entry.range.last));
        }
        init.sort_by_key(|(range, _)| (range.first, range.last));

        if profile.layout == ParameterLayout::Compact {
            assign_compact_addrs(&mut rows, &base_source)?;
            rows.sort_by_key(|row| (row.entry.range.first, row.entry.range.last));
        }

        let mut merged = (*profile).clone();
        merged.entries = rows.into_iter().map(|row| row.entry).collect();
        merged.init_direct = init.into_iter().map(|(range, _)| range).collect();

        if merged.id_count() > u64::from(merged.capacity) {
            return Err(SchemaError::new(
                &base_source,
                "PARAM_CAPACITY",
                format!(
                    "table `{name}` covers {} ids after composition, exceeding capacity {}",
                    merged.id_count(),
                    merged.capacity
                ),
            ));
        }

        composed.insert(
            *profile_idx,
            ComposedParameterTable {
                table: merged,
                sources,
            },
        );
    }

    Ok(composed)
}

/// Compact rows carry no declared `addr`: it is the prefix sum of every
/// preceding row's `count*len + 2` bytes. The whole block must fit `uint16_t`.
fn assign_compact_addrs(rows: &mut [Row], source: &str) -> Result<(), SchemaError> {
    let mut running: u64 = 0;
    for row in rows.iter_mut() {
        let len = row.entry.item_len.filter(|len| *len >= 1).ok_or_else(|| {
            SchemaError::new(
                source,
                "PARAM_COMPACT_LEN",
                format!(
                    "compact table row {} must declare len >= 1",
                    ids_label(row.entry.range)
                ),
            )
        })?;
        row.entry.addr = u32::try_from(running).unwrap_or(u32::MAX);
        running += u64::from(row.entry.range.count()) * u64::from(len) + 2;
        if running > u64::from(u16::MAX) {
            return Err(SchemaError::new(
                source,
                "PARAM_COMPACT_OVERFLOW",
                format!(
                    "compact parameter block is {running} bytes, exceeding uint16_t max (65535)"
                ),
            ));
        }
    }
    Ok(())
}

fn apply_entry(
    rows: &mut Vec<Row>,
    incoming: ParameterEntry,
    fragment_source: &str,
    base_source: &str,
    merge: ParameterMerge,
) -> Result<(), SchemaError> {
    let range = incoming.range;
    if let Some(pos) = rows.iter().position(|row| row.entry.range == range) {
        let existing = &rows[pos];
        match merge {
            ParameterMerge::Append => {
                return Err(SchemaError::new(
                    fragment_source,
                    "PARAM_MERGE_DUPLICATE",
                    format!(
                        "customer fragment `{fragment_source}` adds {} already provided by `{}`; declare `merge: override` to replace an overridable base entry",
                        ids_label(range),
                        existing.source
                    ),
                ));
            }
            ParameterMerge::Override => {
                if !existing.entry.overridable {
                    return Err(SchemaError::new(
                        fragment_source,
                        "PARAM_BASE_IMMUTABLE",
                        format!(
                            "customer fragment `{fragment_source}` tries to override {} from profile `{base_source}` (row owned by `{}`), but the base entry is immutable",
                            ids_label(range),
                            existing.source
                        ),
                    ));
                }
                let overridable = existing.entry.overridable;
                rows[pos] = Row {
                    source: fragment_source.to_string(),
                    entry: ParameterEntry {
                        overridable,
                        ..incoming
                    },
                };
                return Ok(());
            }
        }
    }

    if let Some(existing) = rows.iter().find(|row| row.entry.range.overlaps(range)) {
        return Err(SchemaError::new(
            fragment_source,
            "PARAM_MERGE_CONFLICT",
            format!(
                "customer fragment `{fragment_source}` {} overlap `{}` {}; a fragment may add disjoint entries or override one whole overridable entry",
                ids_label(range),
                existing.source,
                ids_label(existing.entry.range)
            ),
        ));
    }

    rows.push(Row {
        source: fragment_source.to_string(),
        entry: incoming,
    });
    Ok(())
}

fn merge_init_range(
    init: &mut Vec<(IdRange, String)>,
    range: IdRange,
    fragment_source: &str,
) -> Result<(), SchemaError> {
    if let Some((existing, owner)) = init.iter().find(|(current, _)| current.overlaps(range)) {
        return Err(SchemaError::new(
            fragment_source,
            "PARAM_INIT_CONFLICT",
            format!(
                "customer fragment `{fragment_source}` init_direct {} overlaps `{owner}` init_direct {}",
                ids_label(range),
                ids_label(*existing)
            ),
        ));
    }
    init.push((range, fragment_source.to_string()));
    Ok(())
}
