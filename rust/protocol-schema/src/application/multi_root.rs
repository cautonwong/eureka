//! Multi-root schema input: one explicit root per module.
//!
//! CLI syntax is `--module <module-name>=<schema-root-dir>` repeated once per
//! module. A single `--module` is still multi-root mode (module identity and a
//! `schema.lock` are in play); the legacy positional-path invocation remains a
//! separate, module-less path.

use std::path::PathBuf;

use crate::adapters::loader::FsSchemaReader;
use crate::domain::error::SchemaError;
use crate::ports::LoadedSchema;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleRoot {
    pub name: String,
    pub path: PathBuf,
}

impl ModuleRoot {
    pub fn parse(spec: &str) -> Result<Self, SchemaError> {
        let Some((name, path)) = spec.split_once('=') else {
            return Err(SchemaError::new(
                spec,
                "MODULE_SPEC",
                "expected `--module <module-name>=<schema-root-dir>`",
            ));
        };
        let name = name.trim();
        let path = path.trim();
        if name.is_empty() {
            return Err(SchemaError::new(
                spec,
                "MODULE_SPEC",
                "module name before `=` must not be empty",
            ));
        }
        if path.is_empty() {
            return Err(SchemaError::new(
                spec,
                "MODULE_SPEC",
                format!("module `{name}` has an empty schema root"),
            ));
        }
        Ok(Self {
            name: name.to_string(),
            path: PathBuf::from(path),
        })
    }
}

pub fn parse_module_roots(specs: &[String]) -> Result<Vec<ModuleRoot>, SchemaError> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let mut roots = Vec::with_capacity(specs.len());
    for spec in specs {
        roots.push(ModuleRoot::parse(spec)?);
    }
    let mut seen = std::collections::BTreeSet::new();
    for root in &roots {
        if !seen.insert(root.name.clone()) {
            return Err(SchemaError::new(
                &root.name,
                "MODULE_DUPLICATE_NAME",
                format!("module `{}` is declared more than once", root.name),
            ));
        }
    }
    roots.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(roots)
}

/// Load every module root with module identity attached to each document.
pub fn load(roots: &[ModuleRoot]) -> Result<Vec<LoadedSchema>, SchemaError> {
    let pairs: Vec<(String, PathBuf)> = roots
        .iter()
        .map(|root| (root.name.clone(), root.path.clone()))
        .collect();
    FsSchemaReader::load_modules(&pairs)
}
