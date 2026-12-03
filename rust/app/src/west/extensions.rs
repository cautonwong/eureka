use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cli::west::config::{ConfigFile, Configuration};
use crate::cli::west::manifest::{Manifest, Project};

#[derive(Debug, Clone)]
pub struct ExtCommandSpec {
    pub name: String,
    pub help: String,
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
            if let Ok(specs) = parse_west_commands_yml(&yml_path, project) {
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
    _project: &Project,
) -> Result<Vec<ExtCommandSpec>, String> {
    let raw = fs::read_to_string(yml_path)
        .map_err(|e| format!("cannot read {}: {e}", yml_path.display()))?;
    let mut specs = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_class: Option<String> = None;
    let mut cur_help: Option<String> = None;

    let flush = |specs: &mut Vec<ExtCommandSpec>,
                 cur_name: &mut Option<String>,
                 cur_class: &mut Option<String>,
                 cur_help: &mut Option<String>| {
        if let (Some(n), Some(_c)) = (cur_name.take(), cur_class.take()) {
            let h = cur_help.take().unwrap_or_default();
            specs.push(ExtCommandSpec { name: n, help: h });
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
                flush(&mut specs, &mut cur_name, &mut cur_class, &mut cur_help);
            }
            "name" => {
                flush(&mut specs, &mut cur_name, &mut cur_class, &mut cur_help);
                cur_name = Some(val);
            }
            "class" => cur_class = Some(val),
            "help" => cur_help = Some(val),
            _ => {}
        }
    }
    flush(&mut specs, &mut cur_name, &mut cur_class, &mut cur_help);
    Ok(specs)
}

/// Extension commands are Python code by contract. Run them through the
/// original west package, which owns the Python extension API.
pub fn run_extension_command(_spec: &ExtCommandSpec, raw_argv: &[String]) -> ExitCode {
    let Some(src) = find_west_source() else {
        eprintln!(
            "FATAL ERROR: cannot run a Python extension command: no west source tree found. Set WEST_PYTHONPATH to the directory containing west/app/main.py."
        );
        return ExitCode::from(1);
    };
    let Some(python) = find_python(&src) else {
        eprintln!(
            "FATAL ERROR: cannot run a Python extension command: no Python interpreter found. Set WEST_PYTHON to the interpreter path."
        );
        return ExitCode::from(1);
    };

    let status = Command::new(python)
        .env("PYTHONPATH", &src)
        .arg("-m")
        .arg("west.app.main")
        .args(raw_argv)
        .status();
    match status {
        Ok(s) => ExitCode::from((s.code().unwrap_or(1) & 0xFF) as u8),
        Err(e) => {
            eprintln!("FATAL ERROR: failed to run Python extension command: {e}");
            ExitCode::from(1)
        }
    }
}

fn find_west_source() -> Option<PathBuf> {
    if let Ok(value) = env::var("WEST_PYTHONPATH") {
        for raw in value.split(if cfg!(windows) { ';' } else { ':' }) {
            let src = PathBuf::from(raw);
            if src.join("west/app/main.py").is_file() {
                return Some(src);
            }
        }
    }
    let mut bases = Vec::new();
    if let Ok(exe) = env::current_exe() {
        bases.extend(exe.ancestors().map(Path::to_path_buf));
    }
    if let Ok(cwd) = env::current_dir() {
        bases.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    bases.into_iter().find_map(|base| {
        let src = base.join("src");
        src.join("west/app/main.py").is_file().then_some(src)
    })
}

fn find_python(src: &Path) -> Option<PathBuf> {
    if let Ok(value) = env::var("WEST_PYTHON") {
        let p = PathBuf::from(value);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(root) = src.parent() {
        for rel in ["Scripts/python.exe", "bin/python3", "bin/python"] {
            let p = root.join(".venv").join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for name in ["python3", "python"] {
        if let Some(p) = which(name) {
            return Some(p);
        }
    }
    None
}

fn which(exe: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let candidate = dir.join(format!("{exe}.exe"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
