use serde::{Deserialize, Serialize};

use crate::domain::types::fnv1a_64;

/// Supported EdgeC Linux industrial/robotics point-mapping protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgePointProtocol {
    Modbus,
    Iec104,
    Iec61850Mms,
    ZcTopic,
}

impl EdgePointProtocol {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "modbus" => Some(Self::Modbus),
            "iec104" | "iec_104" => Some(Self::Iec104),
            "iec61850_mms" | "iec61850" | "mms" => Some(Self::Iec61850Mms),
            "zc_topic" | "zc_bus" => Some(Self::ZcTopic),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Modbus => "modbus",
            Self::Iec104 => "iec104",
            Self::Iec61850Mms => "iec61850_mms",
            Self::ZcTopic => "zc_topic",
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::Modbus => "EDGE_PROTO_MODBUS",
            Self::Iec104 => "EDGE_PROTO_IEC104",
            Self::Iec61850Mms => "EDGE_PROTO_IEC61850_MMS",
            Self::ZcTopic => "EDGE_PROTO_ZC_TOPIC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EdgeValueType {
    F64 = 0,
    I64 = 1,
    U64 = 2,
    Bool = 3,
}

impl EdgeValueType {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "F64" | "DOUBLE" => Some(Self::F64),
            "I64" | "INT64" => Some(Self::I64),
            "U64" | "UINT64" => Some(Self::U64),
            "BOOL" | "BOOLEAN" => Some(Self::Bool),
            _ => None,
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::F64 => "EDGE_VAL_F64",
            Self::I64 => "EDGE_VAL_I64",
            Self::U64 => "EDGE_VAL_U64",
            Self::Bool => "EDGE_VAL_BOOL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EdgeAccess {
    Ro = 0,
    Wo = 1,
    Rw = 2,
    Control = 3,
}

impl EdgeAccess {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "RO" | "R" | "READ" => Some(Self::Ro),
            "WO" | "W" | "WRITE" => Some(Self::Wo),
            "RW" => Some(Self::Rw),
            "CONTROL" | "CTRL" => Some(Self::Control),
            _ => None,
        }
    }

    pub const fn c_enum(self) -> &'static str {
        match self {
            Self::Ro => "EDGE_ACCESS_RO",
            Self::Wo => "EDGE_ACCESS_WO",
            Self::Rw => "EDGE_ACCESS_RW",
            Self::Control => "EDGE_ACCESS_CONTROL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ModbusRegType {
    Coil = 0,
    DiscreteInput = 1,
    U16 = 2,
    I16 = 3,
    U32 = 4,
    I32 = 5,
    F32 = 6,
    U64 = 7,
    F64 = 8,
}

impl ModbusRegType {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "COIL" => Some(Self::Coil),
            "DISCRETE_INPUT" | "DI" => Some(Self::DiscreteInput),
            "U16" | "UINT16" => Some(Self::U16),
            "I16" | "INT16" => Some(Self::I16),
            "U32" | "UINT32" => Some(Self::U32),
            "I32" | "INT32" => Some(Self::I32),
            "F32" | "FLOAT32" => Some(Self::F32),
            "U64" | "UINT64" => Some(Self::U64),
            "F64" | "FLOAT64" => Some(Self::F64),
            _ => None,
        }
    }
}

/// Strictly-typed protocol address union validated against `EdgePointMappingSchema::protocol`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointAddress {
    Modbus {
        unit_id: u8,
        fc: u8,
        addr: u16,
        reg_type: ModbusRegType,
        count: u16,
    },
    Iec104 {
        ioa: u32,
        asdu_type: u8,
        sbo: bool,
    },
    Iec61850Mms {
        mms_ref: String,
    },
    ZcTopic {
        topic_id: u32,
        latest_wins: bool,
    },
}

impl PointAddress {
    /// Deterministic 64-bit protocol lookup key:
    /// - Modbus: `(unit_id << 24) | (fc << 16) | addr`
    /// - IEC 104: `ioa`
    /// - IEC 61850 MMS: `fnv1a_64(mms_ref)`
    /// - zc_topic: `topic_id`
    pub fn proto_key(&self) -> u64 {
        match self {
            Self::Modbus {
                unit_id, fc, addr, ..
            } => (u64::from(*unit_id) << 24) | (u64::from(*fc) << 16) | u64::from(*addr),
            Self::Iec104 { ioa, .. } => u64::from(*ioa),
            Self::Iec61850Mms { mms_ref } => fnv1a_64(mms_ref.as_bytes()),
            Self::ZcTopic { topic_id, .. } => u64::from(*topic_id),
        }
    }

    /// Packed auxiliary metadata `(aux_flags: u16, aux_param: u32)` emitted into `edge_point_map_entry_t`.
    pub fn aux_fields(&self) -> (u16, u32) {
        match self {
            Self::Modbus {
                reg_type, count, ..
            } => ((*reg_type as u16) & 0xFF, u32::from(*count)),
            Self::Iec104 { asdu_type, sbo, .. } => {
                (u16::from(*asdu_type) | if *sbo { 0x0100 } else { 0 }, 0)
            }
            Self::Iec61850Mms { mms_ref } => (0, mms_ref.len() as u32),
            Self::ZcTopic {
                topic_id,
                latest_wins,
            } => (if *latest_wins { 1 } else { 0 }, *topic_id),
        }
    }

    pub fn protocol(&self) -> EdgePointProtocol {
        match self {
            Self::Modbus { .. } => EdgePointProtocol::Modbus,
            Self::Iec104 { .. } => EdgePointProtocol::Iec104,
            Self::Iec61850Mms { .. } => EdgePointProtocol::Iec61850Mms,
            Self::ZcTopic { .. } => EdgePointProtocol::ZcTopic,
        }
    }
}

/// One declarative EdgeC point-mapping row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgePointEntry {
    pub handle: u32,
    pub name: String,
    pub value_type: EdgeValueType,
    pub access: EdgeAccess,
    pub scale: f64,
    pub offset: f64,
    pub deadband: f64,
    pub address: PointAddress,
    pub control_route: Option<String>,
    pub doc: Option<String>,
    pub forbidden_raw_addr: Option<String>,
}

/// Full declarative point-mapping table for IEMS / FTU / DTU / Robotics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgePointMappingSchema {
    pub name: String,
    pub prefix: String,
    pub protocol: EdgePointProtocol,
    pub schema_version: u32,
    pub points: Vec<EdgePointEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EdgePointStats {
    pub point_count: usize,
    pub control_count: usize,
    pub forward_keys_bytes: usize,
    pub reverse_index_bytes: usize,
}

impl EdgePointMappingSchema {
    /// Points sorted by strictly ascending 64-bit `proto_key` for `O(log N)` forward lookup.
    pub fn sorted_by_proto_key(&self) -> Vec<&EdgePointEntry> {
        let mut refs: Vec<&EdgePointEntry> = self.points.iter().collect();
        refs.sort_by_key(|p| p.address.proto_key());
        refs
    }

    /// Reverse lookup table `(handle, forward_index)` sorted by strictly ascending `handle`.
    pub fn sorted_handle_index(&self) -> Vec<(u32, u16)> {
        let forward = self.sorted_by_proto_key();
        let mut rev: Vec<(u32, u16)> = forward
            .iter()
            .enumerate()
            .map(|(idx, p)| (p.handle, idx as u16))
            .collect();
        rev.sort_by_key(|(h, _)| *h);
        rev
    }

    pub fn stats(&self) -> EdgePointStats {
        let n = self.points.len();
        let ctrl = self
            .points
            .iter()
            .filter(|p| p.access == EdgeAccess::Control)
            .count();
        EdgePointStats {
            point_count: n,
            control_count: ctrl,
            forward_keys_bytes: n * 8,
            reverse_index_bytes: n * (4 + 2),
        }
    }
}
