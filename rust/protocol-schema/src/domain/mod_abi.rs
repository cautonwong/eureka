use serde::{Deserialize, Serialize};

use crate::domain::types::{ScalarType, crc32_ieee};

/// Named 32-bit capability bit (`0..=31`) enforced at Profile M MPU syscall boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbiCapability {
    pub name: String,
    pub bit: u8,
    pub doc: Option<String>,
}

/// Allowed parameter types across Profile S fixed-address & Profile M MPU module boundaries.
/// Raw unpaired pointers are forbidden to prevent Confused Deputy attacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbiParamType {
    /// Fixed-width integer scalar (`uint32_t`, `int32_t`, etc.).
    Scalar(ScalarType),
    /// Read-only buffer pointer; MUST be paired with a `len` scalar parameter in the same method.
    ConstBufPtr,
    /// Writable buffer pointer; MUST be paired with a `len`/`cap` scalar parameter in the same method.
    MutBufPtr,
    /// Pointer to a named pure-POD struct (`const foo_t *` or `foo_t *`) with explicit sizeof contract.
    PodStructPtr { c_type: String, mutable: bool },
    /// Sentinel variant recorded when schema attempted an illegal raw `void*` / internal kernel pointer.
    ForbiddenRawPtr(String),
}

impl AbiParamType {
    pub fn c_decl(&self, name: &str) -> String {
        match self {
            Self::Scalar(s) => format!("{} {}", s.c_name(), name),
            Self::ConstBufPtr => format!("const uint8_t *{name}"),
            Self::MutBufPtr => format!("uint8_t *{name}"),
            Self::PodStructPtr { c_type, mutable } => {
                if *mutable {
                    format!("{c_type} *{name}")
                } else {
                    format!("const {c_type} *{name}")
                }
            }
            Self::ForbiddenRawPtr(raw) => format!("/* FORBIDDEN: {raw} */ void *{name}"),
        }
    }

    pub fn fingerprint(&self) -> String {
        match self {
            Self::Scalar(s) => s.c_name().to_string(),
            Self::ConstBufPtr => "const_u8_ptr".to_string(),
            Self::MutBufPtr => "mut_u8_ptr".to_string(),
            Self::PodStructPtr { c_type, mutable } => {
                if *mutable {
                    format!("mut_pod_ptr:{c_type}")
                } else {
                    format!("const_pod_ptr:{c_type}")
                }
            }
            Self::ForbiddenRawPtr(r) => format!("forbidden:{r}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbiParam {
    pub name: String,
    pub ty: AbiParamType,
    /// For `ConstBufPtr` / `MutBufPtr`, the name of the scalar parameter carrying its byte length.
    pub len_param: Option<String>,
}

/// Append-only method entry inside `nd_<name>_abi_t`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbiMethod {
    pub slot: u32,
    pub name: String,
    pub ret: ScalarType,
    pub required_caps: Vec<String>,
    pub params: Vec<AbiParam>,
    pub doc: Option<String>,
}

/// Versioned pure-POD ABI table shared across Profile S fixed-address dual-partition
/// (`.resident_abi_table`) and Profile M MPU-isolated dynamic modules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModAbiSchema {
    pub name: String,
    pub magic: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    /// Optional Profile S pinned Flash address for `.resident_abi_table` (e.g. `0x0800BF00`).
    pub fixed_addr: Option<u32>,
    pub capabilities: Vec<AbiCapability>,
    pub methods: Vec<AbiMethod>,
}

impl ModAbiSchema {
    /// Deterministic structural IEEE CRC32 over magic, version, capabilities, and ordered method signatures.
    pub fn structural_crc32(&self) -> u32 {
        let mut canonical = String::new();
        canonical.push_str(&format!(
            "mod_abi|{}|{:08x}|{}.{}|",
            self.name, self.magic, self.abi_major, self.abi_minor
        ));
        let mut caps = self.capabilities.clone();
        caps.sort_by_key(|c| c.bit);
        for c in &caps {
            canonical.push_str(&format!("cap:{}={};", c.bit, c.name));
        }
        let mut methods = self.methods.clone();
        methods.sort_by_key(|m| m.slot);
        for m in &methods {
            canonical.push_str(&format!("m:{}={}->{}(", m.slot, m.name, m.ret.c_name()));
            for (i, p) in m.params.iter().enumerate() {
                if i > 0 {
                    canonical.push(',');
                }
                canonical.push_str(&format!(
                    "{}:{}:{}",
                    p.name,
                    p.ty.fingerprint(),
                    p.len_param.as_deref().unwrap_or("")
                ));
            }
            canonical.push_str(")[");
            let mut req = m.required_caps.clone();
            req.sort();
            canonical.push_str(&req.join(","));
            canonical.push_str("];");
        }
        crc32_ieee(canonical.as_bytes())
    }
}
