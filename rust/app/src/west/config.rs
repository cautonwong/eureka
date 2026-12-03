use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFile {
    All,
    System,
    Global,
    Local,
}

impl ConfigFile {
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::System => "system",
            Self::Global => "global",
            Self::Local => "local",
        }
    }
}

/// Ordered INI section/key store preserving section and key insertion order.
#[derive(Debug, Clone, Default)]
struct IniFile {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl IniFile {
    fn parse(text: &str) -> Self {
        let mut ini = Self::default();
        let mut cur_section: Option<String> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[')
                && let Some(end) = rest.find(']')
            {
                let sec = rest[..end].trim().to_string();
                cur_section = Some(sec.clone());
                ini.ensure_section(&sec);
                continue;
            }
            if let Some(ref sec) = cur_section {
                let sep = line.find('=').or_else(|| line.find(':'));
                if let Some(idx) = sep {
                    let key = line[..idx].trim().to_ascii_lowercase();
                    let val = line[idx + 1..].trim().to_string();
                    ini.set(sec, &key, &val);
                }
            }
        }
        ini
    }

    fn ensure_section(&mut self, sec: &str) {
        if !self.sections.iter().any(|(s, _)| s == sec) {
            self.sections.push((sec.to_string(), Vec::new()));
        }
    }

    fn set(&mut self, sec: &str, key: &str, val: &str) {
        let k_low = key.to_ascii_lowercase();
        if let Some((_, entries)) = self.sections.iter_mut().find(|(s, _)| s == sec) {
            if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == &k_low) {
                *existing = val.to_string();
            } else {
                entries.push((k_low, val.to_string()));
            }
        } else {
            self.sections
                .push((sec.to_string(), vec![(k_low, val.to_string())]));
        }
    }

    fn delete(&mut self, sec: &str, key: &str) -> bool {
        let k_low = key.to_ascii_lowercase();
        let mut removed = false;
        if let Some(pos) = self.sections.iter().position(|(s, _)| s == sec) {
            let entries = &mut self.sections[pos].1;
            if let Some(kpos) = entries.iter().position(|(k, _)| k == &k_low) {
                entries.remove(kpos);
                removed = true;
            }
            if entries.is_empty() {
                self.sections.remove(pos);
            }
        }
        removed
    }

    fn serialize(&self) -> String {
        let mut out = String::new();
        for (sec, entries) in &self.sections {
            out.push('[');
            out.push_str(sec);
            out.push_str("]\n");
            for (k, v) in entries {
                out.push_str(k);
                out.push_str(" = ");
                out.push_str(v);
                out.push('\n');
            }
            out.push('\n');
        }
        out
    }

    fn items(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (sec, entries) in &self.sections {
            for (k, v) in entries {
                out.push((format!("{sec}.{k}"), v.clone()));
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct Configuration {
    system_locs: Vec<PathBuf>,
    global_locs: Vec<PathBuf>,
    local_locs: Vec<PathBuf>,
    system: IniFile,
    global: IniFile,
    local: IniFile,
}

fn split_env_paths(val: &str, topdir: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let sep = if cfg!(windows) { ';' } else { ':' };
    for raw in val.split(sep) {
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            out.push(p);
        } else if let Some(td) = topdir {
            out.push(td.join(p));
        } else {
            return Err(format!(
                "'{raw}' is relative but 'west topdir' is not defined"
            ));
        }
    }
    Ok(out)
}

fn default_system_paths() -> Vec<PathBuf> {
    if cfg!(windows) {
        let base = env::var_os("PROGRAMDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"));
        vec![base.join("west").join("config")]
    } else {
        vec![PathBuf::from("/etc/westconfig")]
    }
}

fn default_global_paths() -> Vec<PathBuf> {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        let p = PathBuf::from(xdg).join("west").join("config");
        if p.exists() {
            return vec![p];
        }
    }
    if let Ok(home) = env::var("HOME") {
        let xdg_default = PathBuf::from(&home).join(".config/west/config");
        if xdg_default.exists() {
            return vec![xdg_default];
        }
        return vec![PathBuf::from(home).join(".westconfig")];
    }
    vec![PathBuf::from(".westconfig")]
}

fn read_layer(paths: &[PathBuf]) -> IniFile {
    let mut merged = IniFile::default();
    for path in paths {
        if let Ok(txt) = fs::read_to_string(path) {
            let parsed = IniFile::parse(&txt);
            for (sec, entries) in parsed.sections {
                for (k, v) in entries {
                    merged.set(&sec, &k, &v);
                }
            }
        }
    }
    merged
}

impl Configuration {
    pub fn load(topdir: Option<&Path>) -> Result<Self, String> {
        let system_locs = match env::var("WEST_CONFIG_SYSTEM") {
            Ok(v) if !v.is_empty() => split_env_paths(&v, topdir)?,
            _ => default_system_paths(),
        };
        let global_locs = match env::var("WEST_CONFIG_GLOBAL") {
            Ok(v) if !v.is_empty() => split_env_paths(&v, topdir)?,
            _ => default_global_paths(),
        };
        let local_locs = match env::var("WEST_CONFIG_LOCAL") {
            Ok(v) if !v.is_empty() => split_env_paths(&v, topdir)?,
            _ => match topdir {
                Some(td) => vec![td.join(".west").join("config")],
                None => Vec::new(),
            },
        };

        let system = read_layer(&system_locs);
        let global = read_layer(&global_locs);
        let local = read_layer(&local_locs);

        Ok(Self {
            system_locs,
            global_locs,
            local_locs,
            system,
            global,
            local,
        })
    }

    pub fn get_search_paths(&self, which: ConfigFile) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if matches!(which, ConfigFile::All | ConfigFile::System) {
            out.extend(self.system_locs.clone());
        }
        if matches!(which, ConfigFile::All | ConfigFile::Global) {
            out.extend(self.global_locs.clone());
        }
        if matches!(which, ConfigFile::All | ConfigFile::Local) {
            out.extend(self.local_locs.clone());
        }
        out
    }

    pub fn get_existing_paths(&self, which: ConfigFile) -> Vec<PathBuf> {
        self.get_search_paths(which)
            .into_iter()
            .filter(|p| p.is_file())
            .collect()
    }

    pub fn items(&self, which: ConfigFile) -> Vec<(String, String)> {
        let mut merged = IniFile::default();
        let layers: Vec<&IniFile> = match which {
            ConfigFile::All => vec![&self.system, &self.global, &self.local],
            ConfigFile::System => vec![&self.system],
            ConfigFile::Global => vec![&self.global],
            ConfigFile::Local => vec![&self.local],
        };
        for layer in layers {
            for (sec, entries) in &layer.sections {
                for (k, v) in entries {
                    merged.set(sec, k, v);
                }
            }
        }
        merged.items()
    }

    pub fn get(&self, option: &str, which: ConfigFile) -> Option<String> {
        let (sec, key) = option.split_once('.')?;
        let key_low = key.to_ascii_lowercase();
        let target = format!("{sec}.{key_low}");
        self.items(which)
            .into_iter()
            .find(|(k, _)| k == &target)
            .map(|(_, v)| v)
    }

    pub fn get_bool(&self, option: &str, default: bool, which: ConfigFile) -> bool {
        let Some(v) = self.get(option, which) else {
            return default;
        };
        match v.trim().to_ascii_lowercase().as_str() {
            "1" | "yes" | "true" | "on" => true,
            "0" | "no" | "false" | "off" => false,
            _ => default,
        }
    }

    pub fn aliases(&self) -> Vec<(String, String)> {
        self.items(ConfigFile::All)
            .into_iter()
            .filter_map(|(k, v)| k.strip_prefix("alias.").map(|name| (name.to_string(), v)))
            .collect()
    }

    pub fn set(&mut self, option: &str, value: &str, which: ConfigFile) -> Result<(), String> {
        let Some((sec, key)) = option.split_once('.') else {
            return Err(format!(
                "invalid configuration option \"{option}\"; expected \"section.key\" format"
            ));
        };
        let path = match which {
            ConfigFile::Local | ConfigFile::All => {
                self.local_locs.last().cloned().ok_or_else(|| {
                    "local configuration file not found (not in a west workspace)".to_string()
                })?
            }
            ConfigFile::Global => self
                .global_locs
                .last()
                .cloned()
                .ok_or_else(|| "global configuration file path not defined".to_string())?,
            ConfigFile::System => self
                .system_locs
                .last()
                .cloned()
                .ok_or_else(|| "system configuration file path not defined".to_string())?,
        };
        let mut ini = fs::read_to_string(&path)
            .map(|t| IniFile::parse(&t))
            .unwrap_or_default();
        ini.set(sec, key, value);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("can't create {}: {e}", parent.display()))?;
        }
        fs::write(&path, ini.serialize())
            .map_err(|e| format!("can't update {option}: {e} when writing {}", path.display()))?;
        match which {
            ConfigFile::Local | ConfigFile::All => self.local = read_layer(&self.local_locs),
            ConfigFile::Global => self.global = read_layer(&self.global_locs),
            ConfigFile::System => self.system = read_layer(&self.system_locs),
        }
        Ok(())
    }

    pub fn delete(&mut self, option: &str, which: ConfigFile) -> Result<bool, String> {
        let Some((sec, key)) = option.split_once('.') else {
            return Err(format!(
                "invalid configuration option \"{option}\"; expected \"section.key\" format"
            ));
        };
        let locs: Vec<PathBuf> = match which {
            ConfigFile::All => [
                self.local_locs.as_slice(),
                self.global_locs.as_slice(),
                self.system_locs.as_slice(),
            ]
            .concat(),
            ConfigFile::Local => self.local_locs.clone(),
            ConfigFile::Global => self.global_locs.clone(),
            ConfigFile::System => self.system_locs.clone(),
        };
        let mut deleted_any = false;
        for path in locs {
            if !path.is_file() {
                continue;
            }
            let Ok(txt) = fs::read_to_string(&path) else {
                continue;
            };
            let mut ini = IniFile::parse(&txt);
            if ini.delete(sec, key) {
                fs::write(&path, ini.serialize()).map_err(|e| {
                    format!("can't delete {option}: {e} when writing {}", path.display())
                })?;
                deleted_any = true;
            }
        }
        if deleted_any {
            self.local = read_layer(&self.local_locs);
            self.global = read_layer(&self.global_locs);
            self.system = read_layer(&self.system_locs);
        }
        Ok(deleted_any)
    }
}
