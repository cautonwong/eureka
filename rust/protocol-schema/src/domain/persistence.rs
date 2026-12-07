use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::domain::types::{
    ComputedStructLayout, Endian, PodField, ScalarType, compute_c_struct_layout, crc32_ieee,
};

/// A deterministic golden byte test vector for a persistence struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldenVector {
    pub name: String,
    /// Map of `field_name -> scalar value or array of scalar values`.
    pub values: BTreeMap<String, GoldenValue>,
    /// Optional field name (must be `u32`) automatically populated with IEEE CRC32 over all preceding bytes.
    pub auto_crc32_field: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoldenValue {
    Int(i64),
    Uint(u64),
    Array(Vec<i64>),
}

/// Versioned binary persistence layout (e.g., `brownout_delta_t <= 128 B`, dual-slot snapshot).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistenceSchema {
    pub name: String,
    pub c_type: String,
    pub magic: u32,
    pub version: u32,
    pub endian: Endian,
    pub max_bytes: Option<usize>,
    pub exact_bytes: Option<usize>,
    pub board_holdup_ms: Option<u32>,
    pub page_size_bytes: Option<usize>,
    pub page_write_ms: Option<u32>,
    pub fields: Vec<PodField>,
    pub raw_pointer_fields: Vec<String>,
    pub golden_vectors: Vec<GoldenVector>,
}

impl PersistenceSchema {
    pub fn layout(&self) -> ComputedStructLayout {
        compute_c_struct_layout(&self.fields)
    }

    /// Worst-case page-write duration in milliseconds if hardware parameters are declared.
    pub fn worst_case_write_ms(&self) -> Option<u32> {
        let size = self.layout().size;
        let page_bytes = self.page_size_bytes?;
        let page_ms = self.page_write_ms?;
        if page_bytes == 0 {
            return None;
        }
        let pages = size.div_ceil(page_bytes) as u32;
        Some(pages.saturating_mul(page_ms))
    }

    /// Encode a golden vector into exact C struct bytes (zero-initialized padding) with optional CRC32.
    pub fn encode_golden(&self, vec: &GoldenVector) -> Result<(Vec<u8>, Option<u32>), String> {
        let layout = self.layout();
        let mut buf = vec![0u8; layout.size];

        for (field, fl) in self.fields.iter().zip(layout.fields.iter()) {
            if vec.auto_crc32_field.as_deref() == Some(field.name.as_str()) {
                continue;
            }
            let Some(val) = vec.values.get(&field.name) else {
                continue;
            };
            encode_field_into(
                &mut buf[fl.offset..fl.offset + fl.size],
                field,
                val,
                self.endian,
            )?;
        }

        let mut computed_crc = None;
        if let Some(ref crc_field) = vec.auto_crc32_field {
            let fl = layout
                .fields
                .iter()
                .find(|f| f.name == *crc_field)
                .ok_or_else(|| format!("auto_crc32_field `{crc_field}` not found"))?;
            let crc = crc32_ieee(&buf[..fl.offset]);
            let bytes = match self.endian {
                Endian::Little => crc.to_le_bytes(),
                Endian::Big => crc.to_be_bytes(),
            };
            buf[fl.offset..fl.offset + 4].copy_from_slice(&bytes);
            computed_crc = Some(crc);
        }

        Ok((buf, computed_crc))
    }
}

fn encode_field_into(
    dst: &mut [u8],
    field: &PodField,
    val: &GoldenValue,
    endian: Endian,
) -> Result<(), String> {
    let elem_sz = field.ty.size();
    match val {
        GoldenValue::Int(v) => {
            if field.count != 1 {
                return Err(format!(
                    "field `{}` is an array[{}] but got scalar value",
                    field.name, field.count
                ));
            }
            write_scalar(dst, field.ty, *v as u64, endian);
        }
        GoldenValue::Uint(v) => {
            if field.count != 1 {
                return Err(format!(
                    "field `{}` is an array[{}] but got scalar value",
                    field.name, field.count
                ));
            }
            write_scalar(dst, field.ty, *v, endian);
        }
        GoldenValue::Array(items) => {
            if items.len() > field.count {
                return Err(format!(
                    "field `{}` has capacity {} but golden vector supplied {} elements",
                    field.name,
                    field.count,
                    items.len()
                ));
            }
            for (i, &item) in items.iter().enumerate() {
                let start = i * elem_sz;
                write_scalar(
                    &mut dst[start..start + elem_sz],
                    field.ty,
                    item as u64,
                    endian,
                );
            }
        }
    }
    Ok(())
}

fn write_scalar(dst: &mut [u8], ty: ScalarType, raw: u64, endian: Endian) {
    match ty {
        ScalarType::U8 | ScalarType::I8 | ScalarType::Bool => dst[0] = raw as u8,
        ScalarType::U16 | ScalarType::I16 => {
            let b = match endian {
                Endian::Little => (raw as u16).to_le_bytes(),
                Endian::Big => (raw as u16).to_be_bytes(),
            };
            dst.copy_from_slice(&b);
        }
        ScalarType::U32 | ScalarType::I32 => {
            let b = match endian {
                Endian::Little => (raw as u32).to_le_bytes(),
                Endian::Big => (raw as u32).to_be_bytes(),
            };
            dst.copy_from_slice(&b);
        }
        ScalarType::U64 | ScalarType::I64 => {
            let b = match endian {
                Endian::Little => raw.to_le_bytes(),
                Endian::Big => raw.to_be_bytes(),
            };
            dst.copy_from_slice(&b);
        }
    }
}
