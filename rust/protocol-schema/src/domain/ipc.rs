use serde::{Deserialize, Serialize};

use crate::domain::types::{ComputedStructLayout, PodField, compute_c_struct_layout};

/// Dual-core AMP lock-free shared-SRAM SPSC ring message schema.
/// Enforces pure POD (zero pointers), power-of-two ring capacity, and optional cache-line alignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcPodSchema {
    pub name: String,
    pub c_type: String,
    pub schema_version: u32,
    pub ring_capacity: usize,
    pub cache_line_bytes: Option<usize>,
    pub max_bytes: Option<usize>,
    pub fields: Vec<PodField>,
    pub raw_pointer_fields: Vec<String>,
}

impl IpcPodSchema {
    pub fn layout(&self) -> ComputedStructLayout {
        compute_c_struct_layout(&self.fields)
    }

    /// Total static shared-SRAM footprint for one SPSC ring (header head/tail aligned to cache line + slots).
    pub fn ring_sram_bytes(&self) -> usize {
        let slot_size = self.layout().size;
        let line = self.cache_line_bytes.unwrap_or(4);
        // head (line) + tail (line) + ring_capacity * slot_size
        line.saturating_mul(2)
            .saturating_add(self.ring_capacity.saturating_mul(slot_size))
    }
}
