use serde::{Deserialize, Serialize};

use crate::domain::types::fnv1a_32;

/// Supported wire protocol families for compact 10-byte SoA Flash tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProtocolFamily {
    Dl698,
    Dl645,
    Dlms,
}

impl ProtocolFamily {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dl698" | "698" | "stategrid_698" => Some(Self::Dl698),
            "dl645" | "645" | "stategrid_645" => Some(Self::Dl645),
            "dlms" | "cosem" | "idis_dlms" => Some(Self::Dlms),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dl698 => "dl698",
            Self::Dl645 => "dl645",
            Self::Dlms => "dlms",
        }
    }
}

/// Strongly-typed domain dispatch categories (8..12 categories cover ~80% of objects;
/// complex stateful ops explicitly route via `ND_KIND_CUSTOM`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObjKind {
    Energy = 0,
    Demand = 1,
    Instant = 2,
    ParamU32 = 3,
    ParamI32 = 4,
    ParamBytes = 5,
    Tariff = 6,
    Clock = 7,
    Relay = 8,
    Event = 9,
    Freeze = 10,
    Custom = 11,
}

impl ObjKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "ENERGY" | "ND_KIND_ENERGY" => Some(Self::Energy),
            "DEMAND" | "ND_KIND_DEMAND" => Some(Self::Demand),
            "INSTANT" | "ND_KIND_INSTANT" => Some(Self::Instant),
            "PARAM_U32" | "ND_KIND_PARAM_U32" => Some(Self::ParamU32),
            "PARAM_I32" | "ND_KIND_PARAM_I32" => Some(Self::ParamI32),
            "PARAM_BYTES" | "ND_KIND_PARAM_BYTES" => Some(Self::ParamBytes),
            "TARIFF" | "ND_KIND_TARIFF" => Some(Self::Tariff),
            "CLOCK" | "ND_KIND_CLOCK" => Some(Self::Clock),
            "RELAY" | "ND_KIND_RELAY" => Some(Self::Relay),
            "EVENT" | "ND_KIND_EVENT" => Some(Self::Event),
            "FREEZE" | "ND_KIND_FREEZE" => Some(Self::Freeze),
            "CUSTOM" | "ND_KIND_CUSTOM" => Some(Self::Custom),
            _ => None,
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::Energy => "ND_KIND_ENERGY",
            Self::Demand => "ND_KIND_DEMAND",
            Self::Instant => "ND_KIND_INSTANT",
            Self::ParamU32 => "ND_KIND_PARAM_U32",
            Self::ParamI32 => "ND_KIND_PARAM_I32",
            Self::ParamBytes => "ND_KIND_PARAM_BYTES",
            Self::Tariff => "ND_KIND_TARIFF",
            Self::Clock => "ND_KIND_CLOCK",
            Self::Relay => "ND_KIND_RELAY",
            Self::Event => "ND_KIND_EVENT",
            Self::Freeze => "ND_KIND_FREEZE",
            Self::Custom => "ND_KIND_CUSTOM",
        }
    }
}

/// Wire encoding identifier stored in the 1-byte `wire_type` field of `nd_obj_meta_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WireType {
    AxdrU8 = 0,
    AxdrU16 = 1,
    AxdrU32 = 2,
    AxdrI16 = 3,
    AxdrI32 = 4,
    AxdrU64 = 5,
    AxdrOctet = 6,
    AxdrDateTimeS = 7,
    Bcd2 = 8,
    Bcd3 = 9,
    Bcd4 = 10,
    Bcd6 = 11,
    DlmsU16 = 12,
    DlmsU32 = 13,
    DlmsI32 = 14,
    DlmsOctet = 15,
    Custom = 255,
}

impl WireType {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "AXDR_U8" => Some(Self::AxdrU8),
            "AXDR_U16" => Some(Self::AxdrU16),
            "AXDR_U32" => Some(Self::AxdrU32),
            "AXDR_I16" => Some(Self::AxdrI16),
            "AXDR_I32" => Some(Self::AxdrI32),
            "AXDR_U64" => Some(Self::AxdrU64),
            "AXDR_OCTET" => Some(Self::AxdrOctet),
            "AXDR_DATETIME_S" => Some(Self::AxdrDateTimeS),
            "BCD2" => Some(Self::Bcd2),
            "BCD3" => Some(Self::Bcd3),
            "BCD4" => Some(Self::Bcd4),
            "BCD6" => Some(Self::Bcd6),
            "DLMS_U16" => Some(Self::DlmsU16),
            "DLMS_U32" => Some(Self::DlmsU32),
            "DLMS_I32" => Some(Self::DlmsI32),
            "DLMS_OCTET" => Some(Self::DlmsOctet),
            "CUSTOM" | "WIRE_CUSTOM" => Some(Self::Custom),
            _ => None,
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::AxdrU8 => "ND_WIRE_AXDR_U8",
            Self::AxdrU16 => "ND_WIRE_AXDR_U16",
            Self::AxdrU32 => "ND_WIRE_AXDR_U32",
            Self::AxdrI16 => "ND_WIRE_AXDR_I16",
            Self::AxdrI32 => "ND_WIRE_AXDR_I32",
            Self::AxdrU64 => "ND_WIRE_AXDR_U64",
            Self::AxdrOctet => "ND_WIRE_AXDR_OCTET",
            Self::AxdrDateTimeS => "ND_WIRE_AXDR_DATETIME_S",
            Self::Bcd2 => "ND_WIRE_BCD2",
            Self::Bcd3 => "ND_WIRE_BCD3",
            Self::Bcd4 => "ND_WIRE_BCD4",
            Self::Bcd6 => "ND_WIRE_BCD6",
            Self::DlmsU16 => "ND_WIRE_DLMS_U16",
            Self::DlmsU32 => "ND_WIRE_DLMS_U32",
            Self::DlmsI32 => "ND_WIRE_DLMS_I32",
            Self::DlmsOctet => "ND_WIRE_DLMS_OCTET",
            Self::Custom => "ND_WIRE_CUSTOM",
        }
    }
}

/// Bit-packed 1-byte `perm_sec`:
/// - bit0: R (`0x01`)
/// - bit1: W (`0x02`)
/// - bit2: ACT (`0x04`)
/// - bit3: IR_GATE (`0x08`)
/// - bit4..7: security level (`0..=15`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermSec {
    pub read: bool,
    pub write: bool,
    pub action: bool,
    pub ir_gate: bool,
    pub sec_level: u8,
}

impl PermSec {
    pub const fn encode(self) -> u8 {
        let mut b = 0u8;
        if self.read {
            b |= 0x01;
        }
        if self.write {
            b |= 0x02;
        }
        if self.action {
            b |= 0x04;
        }
        if self.ir_gate {
            b |= 0x08;
        }
        b | ((self.sec_level & 0x0F) << 4)
    }

    pub fn c_expr(self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.read {
            parts.push("ND_PERM_R".to_string());
        }
        if self.write {
            parts.push("ND_PERM_W".to_string());
        }
        if self.action {
            parts.push("ND_PERM_ACT".to_string());
        }
        if self.ir_gate {
            parts.push("ND_PERM_IR_GATE".to_string());
        }
        if self.sec_level > 0 {
            parts.push(format!("ND_SEC_LEVEL({}u)", self.sec_level & 0x0F));
        }
        if parts.is_empty() {
            "0u".to_string()
        } else {
            parts.join(" | ")
        }
    }
}

/// Optional DLMS OBIS identity `(class_id, A.B.C.D.E.F, attr_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DlmsObis {
    pub class_id: u16,
    pub code: [u8; 6],
    pub attr_id: u8,
}

impl DlmsObis {
    pub fn parse_code(s: &str) -> Option<[u8; 6]> {
        let parts: Vec<&str> = s.trim().split(['.', '-', ':']).collect();
        if parts.len() != 6 {
            return None;
        }
        let mut out = [0u8; 6];
        for (i, p) in parts.iter().enumerate() {
            out[i] = p.parse::<u8>().ok()?;
        }
        Some(out)
    }

    /// Deterministic 32-bit key derived from `(class_id_be[2], obis[6], attr_id)`.
    pub fn packed_key(&self) -> u32 {
        let mut buf = [0u8; 9];
        let cid = self.class_id.to_be_bytes();
        buf[0] = cid[0];
        buf[1] = cid[1];
        buf[2..8].copy_from_slice(&self.code);
        buf[8] = self.attr_id;
        fnv1a_32(&buf)
    }

    pub fn format_code(&self) -> String {
        format!(
            "{}.{}.{}.{}.{}.{}",
            self.code[0], self.code[1], self.code[2], self.code[3], self.code[4], self.code[5]
        )
    }
}

/// Optional min/max range for `ND_KIND_PARAM_U32` objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct U32Bounds {
    pub min: u32,
    pub max: u32,
}

/// Single protocol object entry that compiles into 4B key + 6B meta = 10B in Flash `.rodata`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolObject {
    pub key: u32,
    pub key_expr: String,
    pub obis: Option<DlmsObis>,
    pub kind: ObjKind,
    pub wire_type: WireType,
    pub perm_sec: PermSec,
    /// Strongly-typed semantic index inside the domain category (numeric or C enum identifier).
    pub sub_id: String,
    /// Resolution/scale/bounds index (numeric or C enum) for simple kinds; auto-resolved for `Custom` or `bounds`.
    pub arg_or_fn: String,
    /// Explicit C handler name required when `kind == ObjKind::Custom`.
    pub custom_handler: Option<String>,
    /// Optional scalar bounds for `ND_KIND_PARAM_U32` (deduplicated into `k_<prefix>_u32_bounds[]`).
    pub bounds: Option<U32Bounds>,
    /// Optional human comment emitted next to table row.
    pub doc: Option<String>,
    /// Sentinel flag set by loader if caller attempted to inject forbidden raw RAM address / packed hack.
    pub forbidden_raw_addr: Option<String>,
}

/// Full protocol schema compiling into a Cortex-M0 10B-per-entry naturally-aligned SoA Flash table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolSchema {
    pub name: String,
    pub prefix: String,
    pub protocol: ProtocolFamily,
    pub schema_version: u32,
    pub packed_requested: bool,
    pub objects: Vec<ProtocolObject>,
}

/// Exact Cortex-M0 Flash `.rodata` accounting for the SoA table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SoaRomAccounting {
    pub object_count: usize,
    pub custom_count: usize,
    pub simple_count: usize,
    pub bounds_count: usize,
    pub keys_bytes: usize,
    pub meta_bytes: usize,
    pub soa_total_bytes: usize,
    pub bounds_table_bytes: usize,
    pub custom_table_bytes: usize,
    pub ram_bytes: usize,
    pub estimated_switch_bytes_low: usize,
    pub estimated_switch_bytes_high: usize,
}

impl ProtocolSchema {
    /// Return objects sorted by strictly ascending `key` (required for `O(log N)` binary search).
    pub fn sorted_objects(&self) -> Vec<&ProtocolObject> {
        let mut refs: Vec<&ProtocolObject> = self.objects.iter().collect();
        refs.sort_by_key(|o| o.key);
        refs
    }

    /// Deduplicated ordered list of `ND_KIND_CUSTOM` handler symbol names.
    pub fn custom_handlers(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for obj in self.sorted_objects() {
            if obj.kind == ObjKind::Custom
                && let Some(ref h) = obj.custom_handler
                && !out.contains(h)
            {
                out.push(h.clone());
            }
        }
        out
    }

    /// Deduplicated ordered list of `U32Bounds` entries.
    pub fn u32_bounds_table(&self) -> Vec<U32Bounds> {
        let mut out: Vec<U32Bounds> = Vec::new();
        for obj in self.sorted_objects() {
            if let Some(b) = obj.bounds
                && !out.contains(&b)
            {
                out.push(b);
            }
        }
        out
    }

    pub fn rom_accounting(&self) -> SoaRomAccounting {
        let n = self.objects.len();
        let custom_count = self
            .objects
            .iter()
            .filter(|o| o.kind == ObjKind::Custom)
            .count();
        let simple_count = n - custom_count;
        let bounds_count = self.u32_bounds_table().len();
        let custom_unique = self.custom_handlers().len();
        let keys_bytes = n * 4;
        let meta_bytes = n * 6;
        SoaRomAccounting {
            object_count: n,
            custom_count,
            simple_count,
            bounds_count,
            keys_bytes,
            meta_bytes,
            soa_total_bytes: keys_bytes + meta_bytes,
            bounds_table_bytes: bounds_count * 8,
            custom_table_bytes: custom_unique * 4,
            ram_bytes: 0,
            estimated_switch_bytes_low: n * 60,
            estimated_switch_bytes_high: n * 120,
        }
    }
}
