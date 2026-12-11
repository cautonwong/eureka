//! Per-module `schema.lock`: schema input digests plus generated output digests.
//!
//! The lock lives at `<module-root>/schema.lock` and is JSON so both `hx` and
//! firmware tooling can read it without a YAML dependency. Paths are relative to
//! the module root and always use `/` separators.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::adapters::loader::collect_schema_files;
use crate::domain::error::SchemaError;
use crate::ports::GeneratedArtifact;

pub const LOCK_FILE_NAME: &str = "schema.lock";
pub const LOCK_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedFile {
    pub module: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaLock {
    pub version: u32,
    pub module: String,
    pub inputs: Vec<LockedFile>,
    pub outputs: Vec<LockedFile>,
}

pub fn lock_path(module_root: &Path) -> PathBuf {
    module_root.join(LOCK_FILE_NAME)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn rel_path(module_root: &Path, path: &Path) -> String {
    path.strip_prefix(module_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Digest every schema input under the module root, sorted by relative path.
pub fn input_digests(module: &str, module_root: &Path) -> Result<Vec<LockedFile>, SchemaError> {
    let mut files = Vec::new();
    collect_schema_files(module_root, &mut files)?;
    files.sort();
    files.dedup();

    let mut out = Vec::with_capacity(files.len());
    for path in files {
        let bytes = fs::read(&path).map_err(|e| {
            SchemaError::new(
                path.to_string_lossy(),
                "LOCK_IO_READ",
                format!("cannot read schema input: {e}"),
            )
        })?;
        out.push(LockedFile {
            module: module.to_string(),
            path: rel_path(module_root, &path),
            sha256: sha256_hex(&bytes),
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn output_digests(module: &str, artifacts: &[GeneratedArtifact]) -> Vec<LockedFile> {
    let mut out: Vec<LockedFile> = artifacts
        .iter()
        .map(|artifact| LockedFile {
            module: module.to_string(),
            path: artifact.relative_path.to_string_lossy().replace('\\', "/"),
            sha256: sha256_hex(artifact.content.as_bytes()),
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn build_lock(
    module: &str,
    module_root: &Path,
    artifacts: &[GeneratedArtifact],
) -> Result<SchemaLock, SchemaError> {
    Ok(SchemaLock {
        version: LOCK_VERSION,
        module: module.to_string(),
        inputs: input_digests(module, module_root)?,
        outputs: output_digests(module, artifacts),
    })
}

pub fn write_lock(module_root: &Path, lock: &SchemaLock) -> Result<(), SchemaError> {
    let path = lock_path(module_root);
    let mut text = serde_json::to_string_pretty(lock).map_err(|e| {
        SchemaError::new(
            path.to_string_lossy(),
            "LOCK_SERIALIZE",
            format!("cannot serialize schema.lock: {e}"),
        )
    })?;
    text.push('\n');
    fs::write(&path, text).map_err(|e| {
        SchemaError::new(
            path.to_string_lossy(),
            "LOCK_IO_WRITE",
            format!("cannot write schema.lock: {e}"),
        )
    })
}

pub fn read_lock(module_root: &Path) -> Result<SchemaLock, SchemaError> {
    let path = lock_path(module_root);
    let raw = fs::read_to_string(&path).map_err(|e| {
        SchemaError::new(
            path.to_string_lossy(),
            "LOCK_MISSING",
            format!(
                "cannot read schema.lock: {e}; run `hx schema gen --module <name>=<root> -o <dir> --write-lock`"
            ),
        )
    })?;
    let lock: SchemaLock = serde_json::from_str(&raw).map_err(|e| {
        SchemaError::new(
            path.to_string_lossy(),
            "LOCK_PARSE",
            format!("invalid schema.lock JSON: {e}"),
        )
    })?;
    if lock.version != LOCK_VERSION {
        return Err(SchemaError::new(
            path.to_string_lossy(),
            "LOCK_VERSION",
            format!(
                "schema.lock version {} is unsupported (expected {LOCK_VERSION})",
                lock.version
            ),
        ));
    }
    Ok(lock)
}

fn index(entries: &[LockedFile]) -> BTreeMap<&str, &str> {
    entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.sha256.as_str()))
        .collect()
}

/// Compare current inputs and outputs against the lock.
///
/// Returns one human-readable issue per stale identity; an empty vector means
/// the lock is current. Every message names the owning module.
pub fn verify_lock(
    module: &str,
    module_root: &Path,
    artifacts: &[GeneratedArtifact],
    output_dir: &Path,
) -> Result<Vec<String>, SchemaError> {
    let lock = read_lock(module_root)?;
    let mut issues = Vec::new();

    if lock.module != module {
        issues.push(format!(
            "module `{module}`: schema.lock names module `{}`",
            lock.module
        ));
    }

    let current_inputs = input_digests(module, module_root)?;
    compare(
        module,
        "schema input",
        &lock.inputs,
        &current_inputs,
        &mut issues,
    );

    let current_outputs = output_digests(module, artifacts);
    compare(
        module,
        "generated output",
        &lock.outputs,
        &current_outputs,
        &mut issues,
    );

    for locked in &lock.outputs {
        let full = output_dir.join(&locked.path);
        match fs::read(&full) {
            Err(_) => issues.push(format!(
                "module `{module}`: generated output `{}` is missing from {}",
                locked.path,
                output_dir.display()
            )),
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                let digest = sha256_hex(text.as_bytes());
                if digest != locked.sha256 {
                    issues.push(format!(
                        "module `{module}`: generated output `{}` differs from schema.lock",
                        locked.path
                    ));
                }
            }
        }
    }

    Ok(issues)
}

fn compare(
    module: &str,
    label: &str,
    locked: &[LockedFile],
    current: &[LockedFile],
    issues: &mut Vec<String>,
) {
    let locked_idx = index(locked);
    let current_idx = index(current);

    for (path, digest) in &locked_idx {
        match current_idx.get(path) {
            None => issues.push(format!(
                "module `{module}`: stale {label} `{path}` is recorded in schema.lock but no longer present"
            )),
            Some(current_digest) if *current_digest != *digest => issues.push(format!(
                "module `{module}`: stale {label} `{path}` digest changed since schema.lock was written"
            )),
            Some(_) => {}
        }
    }
    for path in current_idx.keys() {
        if !locked_idx.contains_key(path) {
            issues.push(format!(
                "module `{module}`: stale {label} `{path}` is not recorded in schema.lock"
            ));
        }
    }
}
