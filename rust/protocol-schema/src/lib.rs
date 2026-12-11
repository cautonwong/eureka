//! HFP 3.0 single-source `protocol-schema` compiler crate.
//!
//! Architecture follows DDD + Clean Architecture:
//! - `domain`: pure models, Cortex-M0 10B SoA layout math, persistence C11 layout & CRC32,
//!   IPC POD & Profile S/M `mod_abi` invariants (zero filesystem I/O).
//! - `ports`: consumer-defined `SchemaReader` and `ArtifactStore` traits.
//! - `application`: deterministic C11 codegen, byte-for-byte drift verification (`verify`),
//!   ROM/RAM budget inspection (`inspect`), and built-in positive/negative `self_check`.
//! - `adapters`: strict YAML/TOML/JSON loader and filesystem store.

#![forbid(unsafe_code)]

pub mod adapters;
pub mod application;
pub mod domain;
pub mod ports;

use crate::domain::error::SchemaDiagnostics;
use crate::domain::validate::validate_document;
use crate::ports::LoadedSchema;

/// Validate a batch of loaded schemas and aggregate all diagnostics.
pub fn validate_all(schemas: &[LoadedSchema]) -> SchemaDiagnostics {
    let mut all = SchemaDiagnostics::default();
    for loaded in schemas {
        all.extend(validate_document(
            &loaded.display_source(),
            &loaded.document,
        ));
    }
    all
}
