use std::path::PathBuf;

use crate::domain::document::SchemaDocument;
use crate::domain::error::SchemaError;

/// One deterministic generated file (always normalized to LF `\n` line endings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedArtifact {
    pub relative_path: PathBuf,
    pub content: String,
}

/// Loaded schema paired with its logical source path/name and owning module.
///
/// `module` is `None` for the legacy single-root invocation. Multi-root callers
/// set it so every diagnostic and lock entry can name the owning module.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSchema {
    pub source: String,
    pub module: Option<String>,
    pub document: SchemaDocument,
}

impl LoadedSchema {
    /// Diagnostic label that names the module when one is known.
    pub fn display_source(&self) -> String {
        match &self.module {
            Some(module) => format!("{module}:{}", self.source),
            None => self.source.clone(),
        }
    }
}

/// Consumer-defined input port for loading schema documents from any source.
pub trait SchemaReader {
    fn load_schemas(&self) -> Result<Vec<LoadedSchema>, SchemaError>;
}

/// Consumer-defined output port for reading/writing generated artifacts.
pub trait ArtifactStore {
    fn read_existing(&self, rel: &std::path::Path) -> Result<Option<String>, SchemaError>;
    fn write_artifact(&self, artifact: &GeneratedArtifact) -> Result<(), SchemaError>;
    fn list_existing_files(&self) -> Result<Vec<PathBuf>, SchemaError>;
}
