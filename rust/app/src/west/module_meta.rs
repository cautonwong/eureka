//! Zephyr-standard `hfp-module.yml` manifest reader.
//!
//! A module lives in `<root>/modules/<module>/` and describes itself with one
//! `hfp-module.yml` (ADR-0009 §2.1). Only the Zephyr standard field set is
//! accepted:
//!
//! - `name`
//! - `build.cmake`
//! - `build.kconfig`
//! - `build.depends`
//! - `blobs[]` with `path`, `sha256`, `type`, `version`, `license`
//!
//! Any other key is rejected with the manifest path and the offending key, so
//! a typo cannot silently drop a dependency. `build.depends` is the module DAG
//! edge list consumed by `west::cmake_gen`.

use std::path::{Path, PathBuf};

use protocol_schema::adapters::yaml_parser::parse_yaml;
use serde_json::{Map, Value};

/// Manifest file name expected in every module directory.
pub const MODULE_MANIFEST: &str = "hfp-module.yml";

const TOP_LEVEL_KEYS: &[&str] = &["name", "build", "blobs"];
const BUILD_KEYS: &[&str] = &["cmake", "kconfig", "depends"];
const BLOB_KEYS: &[&str] = &["path", "sha256", "type", "version", "license"];

/// One parsed `hfp-module.yml` together with the directory it describes.
#[derive(Debug, Clone)]
pub struct Module {
    pub name: String,
    pub build: ModuleBuild,
    /// Parsed and validated because the field is part of the accepted Zephyr
    /// schema; artifact verification consumes it in a later unit.
    #[allow(dead_code)]
    pub blobs: Vec<ModuleBlob>,
    pub dir: PathBuf,
    pub manifest_path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct ModuleBuild {
    pub cmake: Option<String>,
    /// Parsed and validated; no Kconfig merge is generated yet.
    #[allow(dead_code)]
    pub kconfig: Option<String>,
    pub depends: Vec<String>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ModuleBlob {
    pub path: String,
    pub sha256: Option<String>,
    pub r#type: Option<String>,
    pub version: Option<String>,
    pub license: Option<String>,
}

/// Scan `<root>/modules/*/hfp-module.yml` and return the modules sorted by
/// directory name. Directories without a manifest are ignored so build output
/// or scratch directories can live beside modules.
pub fn discover_modules(root: &Path) -> Result<Vec<Module>, String> {
    let modules_dir = root.join("modules");
    if !modules_dir.is_dir() {
        return Err(format!(
            "{}: no modules directory (expected <root>/modules/<module>/{MODULE_MANIFEST})",
            modules_dir.display()
        ));
    }

    let entries =
        std::fs::read_dir(&modules_dir).map_err(|e| format!("{}: {e}", modules_dir.display()))?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("{}: {e}", modules_dir.display()))?
            .path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();

    let mut modules: Vec<Module> = Vec::new();
    for dir in dirs {
        let manifest_path = dir.join(MODULE_MANIFEST);
        if !manifest_path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        modules.push(parse_module(dir, &manifest_path, &text)?);
    }

    for (i, module) in modules.iter().enumerate() {
        if let Some(dup) = modules[..i].iter().find(|m| m.name == module.name) {
            return Err(format!(
                "{}: duplicate module name \"{}\" (also declared by {})",
                module.manifest_path.display(),
                module.name,
                dup.manifest_path.display()
            ));
        }
    }

    Ok(modules)
}

/// Parse one manifest whose module directory is `dir`.
pub fn parse_module(dir: PathBuf, manifest_path: &Path, text: &str) -> Result<Module, String> {
    let path = manifest_path.display().to_string();
    let value = parse_yaml(text).map_err(|e| format!("{path}: {e}"))?;
    let Value::Object(map) = value else {
        return Err(format!("{path}: expected a YAML mapping at the top level"));
    };
    reject_unknown_keys(&map, TOP_LEVEL_KEYS, &path, "")?;

    let name = required_string(&map, "name", &path, "")?.to_string();
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!(
            "{path}: module name \"{name}\" may only contain ASCII letters, digits, '-', '_' and '.'"
        ));
    }

    let build = match map.get("build") {
        None | Some(Value::Null) => ModuleBuild::default(),
        Some(value) => parse_build(value, &path)?,
    };
    let blobs = match map.get("blobs") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            let mut blobs = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                blobs.push(parse_blob(item, &path, i)?);
            }
            blobs
        }
        Some(_) => return Err(format!("{path}: `blobs` must be a sequence")),
    };

    Ok(Module {
        name,
        build,
        blobs,
        dir,
        manifest_path: manifest_path.to_path_buf(),
    })
}

fn parse_build(value: &Value, path: &str) -> Result<ModuleBuild, String> {
    let Value::Object(map) = value else {
        return Err(format!("{path}: `build` must be a mapping"));
    };
    reject_unknown_keys(map, BUILD_KEYS, path, "build.")?;

    let mut build = ModuleBuild {
        cmake: optional_string(map, "cmake", path, "build.")?,
        kconfig: optional_string(map, "kconfig", path, "build.")?,
        depends: Vec::new(),
    };

    match map.get("depends") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for item in items {
                let Value::String(dep) = item else {
                    return Err(format!(
                        "{path}: `build.depends` entries must be module names"
                    ));
                };
                if dep.is_empty() {
                    return Err(format!("{path}: `build.depends` contains an empty name"));
                }
                if !build.depends.contains(dep) {
                    build.depends.push(dep.clone());
                }
            }
        }
        Some(_) => {
            return Err(format!(
                "{path}: `build.depends` must be a sequence of module names"
            ));
        }
    }

    Ok(build)
}

fn parse_blob(value: &Value, path: &str, index: usize) -> Result<ModuleBlob, String> {
    let Value::Object(map) = value else {
        return Err(format!("{path}: `blobs[{index}]` must be a mapping"));
    };
    let prefix = format!("blobs[{index}].");
    reject_unknown_keys(map, BLOB_KEYS, path, &prefix)?;
    Ok(ModuleBlob {
        path: required_string(map, "path", path, &prefix)?.to_string(),
        sha256: optional_string(map, "sha256", path, &prefix)?,
        r#type: optional_string(map, "type", path, &prefix)?,
        version: optional_string(map, "version", path, &prefix)?,
        license: optional_string(map, "license", path, &prefix)?,
    })
}

fn reject_unknown_keys(
    map: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
    prefix: &str,
) -> Result<(), String> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            let qualified = format!("{prefix}{key}");
            let list = allowed
                .iter()
                .map(|k| format!("{prefix}{k}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "{path}: unknown key \"{qualified}\" (allowed: {list})"
            ));
        }
    }
    Ok(())
}

fn required_string<'a>(
    map: &'a Map<String, Value>,
    key: &str,
    path: &str,
    prefix: &str,
) -> Result<&'a str, String> {
    match map.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s),
        Some(_) => Err(format!(
            "{path}: `{prefix}{key}` must be a non-empty string"
        )),
        None => Err(format!("{path}: missing required key `{prefix}{key}`")),
    }
}

fn optional_string(
    map: &Map<String, Value>,
    key: &str,
    path: &str,
    prefix: &str,
) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        Some(_) => Err(format!(
            "{path}: `{prefix}{key}` must be a non-empty string"
        )),
    }
}
