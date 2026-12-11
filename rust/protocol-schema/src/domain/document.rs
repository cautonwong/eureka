use serde::{Deserialize, Serialize};

use crate::domain::edge_698::Edge698RegistrySchema;
use crate::domain::edge_point::EdgePointMappingSchema;
use crate::domain::ipc::IpcPodSchema;
use crate::domain::mod_abi::ModAbiSchema;
use crate::domain::parameter_table::ParameterTableSchema;
use crate::domain::persistence::PersistenceSchema;
use crate::domain::protocol::ProtocolSchema;

/// Top-level single-source schema document union covering both MCU (HFP 3.0)
/// and Linux Edge (EdgeC ENDSTATE v2.3) families with strict orthogonality.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SchemaDocument {
    Protocol(ProtocolSchema),
    Persistence(PersistenceSchema),
    IpcPod(IpcPodSchema),
    ModAbi(ModAbiSchema),
    Edge698Registry(Edge698RegistrySchema),
    EdgePointMapping(EdgePointMappingSchema),
    ParameterTable(ParameterTableSchema),
}

impl SchemaDocument {
    pub fn name(&self) -> &str {
        match self {
            Self::Protocol(p) => &p.name,
            Self::Persistence(p) => &p.name,
            Self::IpcPod(p) => &p.name,
            Self::ModAbi(m) => &m.name,
            Self::Edge698Registry(r) => &r.name,
            Self::EdgePointMapping(m) => &m.name,
            Self::ParameterTable(p) => &p.name,
        }
    }

    pub const fn kind_label(&self) -> &'static str {
        match self {
            Self::Protocol(_) => "protocol",
            Self::Persistence(_) => "persistence",
            Self::IpcPod(_) => "ipc_pod",
            Self::ModAbi(_) => "mod_abi",
            Self::Edge698Registry(_) => "edge_698_registry",
            Self::EdgePointMapping(_) => "edge_point_mapping",
            Self::ParameterTable(_) => "parameter_table",
        }
    }

    /// C symbol prefix owned by this document, when the schema kind declares one.
    ///
    /// Persistence/IPC/ABI documents derive their symbols from `name`, so only
    /// protocol-family documents participate in cross-module prefix ownership.
    pub fn prefix(&self) -> Option<&str> {
        match self {
            Self::Protocol(p) => Some(&p.prefix),
            Self::Edge698Registry(r) => Some(&r.prefix),
            Self::EdgePointMapping(m) => Some(&m.prefix),
            Self::ParameterTable(p) => Some(&p.prefix),
            Self::Persistence(_) | Self::IpcPod(_) | Self::ModAbi(_) => None,
        }
    }
}
