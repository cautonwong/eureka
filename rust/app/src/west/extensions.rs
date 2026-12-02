use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::west::config::{ConfigFile, Configuration};
use crate::cli::west::manifest::{Manifest, Project};

#[derive(Debug, Clone)]
pub struct ExtCommandSpec {
    pub name: String,
    pub help: String,
    pub py_file: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ExtCommandGroup {
    pub project_name: String,
    pub project_path: String,
    pub specs: Vec<ExtCommandSpec>,
}

/// Discover extension commands from `west-commands.yml` files declared by projects in `manifest`.
pub fn discover_extensions(manifest: &Manifest, config: &Configuration) -> Vec<ExtCommandGroup> {
    if !config.get_bool("commands.allow_extensions", true, ConfigFile::All) {
        return Vec::new();
    }
    let mut groups = Vec::new();
    for project in &manifest.projects {
        if !project.is_manifest_project && !manifest.is_active(project) {
            continue;
        }
        if project.west_commands.is_empty() {
            continue;
        }
        let Some(ref proj_abs) = project.abspath else {
            continue;
        };
        let mut proj_specs = Vec::new();
        for rel in &project.west_commands {
            let yml_path = proj_abs.join(rel);
            if let Ok(specs) = parse_west_commands_yml(&yml_path, proj_abs, project) {
                proj_specs.extend(specs);
            }
        }
        if !proj_specs.is_empty() {
            groups.push(ExtCommandGroup {
                project_name: project.name.clone(),
                project_path: project.path.clone(),
                specs: proj_specs,
            });
        }
    }
    groups
}

/// Lightweight parser for `west-commands-schema.yml`.
fn parse_west_commands_yml(
    yml_path: &Path,
    project_abs: &Path,
    _project: &Project,
) -> Result<Vec<ExtCommandSpec>, String> {
    let raw = fs::read_to_string(yml_path)
        .map_err(|e| format!("cannot read {}: {e}", yml_path.display()))?;
    let mut specs = Vec::new();
    let mut cur_file: Option<String> = None;
    let mut cur_name: Option<String> = None;
    let mut cur_class: Option<String> = None;
    let mut cur_help: Option<String> = None;

    let flush = |specs: &mut Vec<ExtCommandSpec>,
                 cur_file: &Option<String>,
                 cur_name: &mut Option<String>,
                 cur_class: &mut Option<String>,
                 cur_help: &mut Option<String>| {
        if let (Some(f), Some(n), Some(_c)) = (cur_file.as_ref(), cur_name.take(), cur_class.take())
        {
            let h = cur_help.take().unwrap_or_default();
            specs.push(ExtCommandSpec {
                name: n,
                help: h,
                py_file: project_abs.join(f),
            });
        } else {
            *cur_name = None;
            *cur_class = None;
            *cur_help = None;
        }
    };

    for line in raw.lines() {
        let stripped = line.split('#').next().unwrap_or("").trim();
        if stripped.is_empty() || stripped == "west-commands:" || stripped == "commands:" {
            continue;
        }
        let item = stripped.strip_prefix("- ").unwrap_or(stripped).trim();
        let Some((k, v)) = item.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        match key {
            "file" => {
                flush(
                    &mut specs,
                    &cur_file,
                    &mut cur_name,
                    &mut cur_class,
                    &mut cur_help,
                );
                cur_file = Some(val);
            }
            "name" => {
                flush(
                    &mut specs,
                    &cur_file,
                    &mut cur_name,
                    &mut cur_class,
                    &mut cur_help,
                );
                cur_name = Some(val);
            }
            "class" => cur_class = Some(val),
            "help" => cur_help = Some(val),
            _ => {}
        }
    }
    flush(
        &mut specs,
        &cur_file,
        &mut cur_name,
        &mut cur_class,
        &mut cur_help,
    );
    Ok(specs)
}

/// ADR-007: Report discovered external Python extension command without spawning Python from the pure-Rust binary.
pub fn run_extension_command(spec: &ExtCommandSpec, _raw_argv: &[String]) -> ExitCode {
    eprintln!(
        "FATAL ERROR: \"{}\" is an external Python extension command ({}); the standalone pure-Rust west binary does not spawn Python interpreters. Run it with Python west if needed.",
        spec.name,
        spec.py_file.display()
    );
    ExitCode::from(1)
}
