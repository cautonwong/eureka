use serde::{Deserialize, Serialize};

/// Pure C11 fixed-width scalar POD types permitted across persistence, IPC, and mod_abi boundaries.
/// Raw pointers, `size_t`, `long`, and floats are intentionally excluded from wire/storage layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScalarType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    Bool,
}

impl ScalarType {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "u8" | "uint8_t" => Some(Self::U8),
            "i8" | "int8_t" => Some(Self::I8),
            "u16" | "uint16_t" => Some(Self::U16),
            "i16" | "int16_t" => Some(Self::I16),
            "u32" | "uint32_t" => Some(Self::U32),
            "i32" | "int32_t" => Some(Self::I32),
            "u64" | "uint64_t" => Some(Self::U64),
            "i64" | "int64_t" => Some(Self::I64),
            "bool" => Some(Self::Bool),
            _ => None,
        }
    }

    pub const fn c_name(self) -> &'static str {
        match self {
            Self::U8 => "uint8_t",
            Self::I8 => "int8_t",
            Self::U16 => "uint16_t",
            Self::I16 => "int16_t",
            Self::U32 => "uint32_t",
            Self::I32 => "int32_t",
            Self::U64 => "uint64_t",
            Self::I64 => "int64_t",
            Self::Bool => "uint8_t",
        }
    }

    pub const fn size(self) -> usize {
        match self {
            Self::U8 | Self::I8 | Self::Bool => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 => 4,
            Self::U64 | Self::I64 => 8,
        }
    }

    pub const fn align(self) -> usize {
        self.size()
    }
}

/// Byte order for persistence golden vectors and wire serialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Endian {
    #[default]
    Little,
    Big,
}

/// A field in a pure-POD C11 struct (scalar or fixed-length array).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodField {
    pub name: String,
    pub ty: ScalarType,
    pub count: usize,
    pub doc: Option<String>,
}

impl PodField {
    pub const fn is_array(&self) -> bool {
        self.count > 1
    }

    pub const fn byte_size(&self) -> usize {
        self.ty.size() * self.count
    }

    pub const fn align(&self) -> usize {
        self.ty.align()
    }
}

/// Computed C11 natural-alignment layout for a single field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComputedFieldLayout {
    pub name: String,
    pub c_type: &'static str,
    pub count: usize,
    pub offset: usize,
    pub size: usize,
    pub align: usize,
    pub padding_before: usize,
}

/// Computed C11 natural-alignment layout for a full struct (matching ARM EABI & x86-64 LP64/LLP64
/// for fixed-width standard integer types).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComputedStructLayout {
    pub fields: Vec<ComputedFieldLayout>,
    pub size: usize,
    pub align: usize,
    pub trailing_padding: usize,
}

pub fn align_up(offset: usize, align: usize) -> usize {
    debug_assert!(align.is_power_of_two());
    (offset + (align - 1)) & !(align - 1)
}

pub fn compute_c_struct_layout(fields: &[PodField]) -> ComputedStructLayout {
    let mut offset = 0usize;
    let mut max_align = 1usize;
    let mut computed = Vec::with_capacity(fields.len());

    for f in fields {
        let align = f.align();
        if align > max_align {
            max_align = align;
        }
        let aligned = align_up(offset, align);
        let padding_before = aligned - offset;
        let size = f.byte_size();
        computed.push(ComputedFieldLayout {
            name: f.name.clone(),
            c_type: f.ty.c_name(),
            count: f.count,
            offset: aligned,
            size,
            align,
            padding_before,
        });
        offset = aligned + size;
    }

    let final_size = if fields.is_empty() {
        0
    } else {
        align_up(offset, max_align)
    };
    let trailing_padding = final_size - offset;

    ComputedStructLayout {
        fields: computed,
        size: final_size,
        align: max_align,
        trailing_padding,
    }
}

/// Standard IEEE 802.3 CRC-32 (polynomial 0xEDB88320, reflected) used for persistence golden vectors
/// and `mod_abi` structural fingerprints.
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Deterministic 32-bit FNV-1a hash used to pack DLMS `(class_id, obis[6], attr_id)` into a 4-byte
/// naturally-aligned SoA key (with build-time collision rejection in `validate.rs`).
pub fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Deterministic 64-bit FNV-1a hash used for IEC 61850 MMS reference keys in `EdgePointMapping`.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// Validate a C11 identifier (ASCII letters/digits/underscore, non-empty, not starting with digit).
pub fn is_valid_c_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reject forbidden raw-pointer / RAM-address field strings in schemas.
pub fn looks_like_raw_pointer(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.contains('*')
        || trimmed.eq_ignore_ascii_case("ptr")
        || trimmed.eq_ignore_ascii_case("void*")
        || trimmed.eq_ignore_ascii_case("uintptr_t")
        || trimmed.eq_ignore_ascii_case("intptr_t")
}
