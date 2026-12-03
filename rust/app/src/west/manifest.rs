use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::cli::west::config::{ConfigFile, Configuration};
use crate::cli::west::git;

pub const SCHEMA_VERSION: &str = "1.2";
pub const DEFAULT_REV: &str = "master";
pub const MANIFEST_PROJECT_INDEX: usize = 0;
pub const QUAL_MANIFEST_REV_BRANCH: &str = "refs/heads/manifest-rev";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFlag {
    Default,
    Ignore,
    IgnoreProjects,
}

#[derive(Debug, Clone)]
pub struct Remote {
    pub url_base: String,
}

#[derive(Debug, Clone)]
pub struct Defaults {
    pub remote: Option<String>,
    pub revision: String,
}

#[derive(Debug, Clone)]
pub struct SubmoduleSpec {
    pub path: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Submodules {
    Bool(bool),
    List(Vec<SubmoduleSpec>),
}

#[derive(Debug, Clone)]
pub struct Project {
    pub name: String,
    pub is_manifest_project: bool,
    pub description: Option<String>,
    pub url: Option<String>,
    pub revision: String,
    pub path: String,
    pub abspath: Option<PathBuf>,
    pub clone_depth: Option<i64>,
    pub submodules: Submodules,
    pub west_commands: Vec<String>,
    pub groups: Vec<String>,
    pub userdata: Option<Value>,
}

impl Project {
    pub fn posixpath(&self) -> Option<String> {
        self.abspath
            .as_ref()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    }

    pub fn is_cloned(&self) -> bool {
        self.abspath.as_ref().is_some_and(|p| git::is_git_repo(p))
    }

    pub fn sha(&self, rev: &str) -> Result<String, String> {
        let dir = self
            .abspath
            .as_ref()
            .ok_or_else(|| format!("project {} has no abspath", self.name))?;
        git::rev_parse_sha(dir, rev)
    }

    pub fn is_ancestor_of(&self, rev1: &str, rev2: &str) -> Result<bool, String> {
        let dir = self
            .abspath
            .as_ref()
            .ok_or_else(|| format!("project {} has no abspath", self.name))?;
        git::is_ancestor_of(dir, rev1, rev2)
    }

    pub fn as_dict(&self, frozen_sha: Option<String>) -> Value {
        let mut m = Map::new();
        m.insert("name".into(), Value::String(self.name.clone()));
        if let Some(ref desc) = self.description {
            m.insert("description".into(), Value::String(desc.clone()));
        }
        if let Some(ref url) = self.url {
            m.insert("url".into(), Value::String(url.clone()));
        }
        let rev = frozen_sha.unwrap_or_else(|| self.revision.clone());
        m.insert("revision".into(), Value::String(rev));
        if self.path != self.name {
            m.insert("path".into(), Value::String(self.path.clone()));
        }
        if let Some(depth) = self.clone_depth {
            m.insert("clone-depth".into(), json!(depth));
        }
        match &self.submodules {
            Submodules::Bool(true) => {
                m.insert("submodules".into(), Value::Bool(true));
            }
            Submodules::Bool(false) => {}
            Submodules::List(list) => {
                let items: Vec<Value> = list
                    .iter()
                    .map(|s| {
                        let mut sm = Map::new();
                        if let Some(ref n) = s.name {
                            sm.insert("name".into(), Value::String(n.clone()));
                        }
                        sm.insert("path".into(), Value::String(s.path.clone()));
                        Value::Object(sm)
                    })
                    .collect();
                m.insert("submodules".into(), Value::Array(items));
            }
        }
        if !self.west_commands.is_empty() {
            if self.west_commands.len() == 1 {
                m.insert(
                    "west-commands".into(),
                    Value::String(self.west_commands[0].clone()),
                );
            } else {
                m.insert(
                    "west-commands".into(),
                    Value::Array(
                        self.west_commands
                            .iter()
                            .map(|s| Value::String(s.clone()))
                            .collect(),
                    ),
                );
            }
        }
        if !self.groups.is_empty() {
            m.insert(
                "groups".into(),
                Value::Array(
                    self.groups
                        .iter()
                        .map(|g| Value::String(g.clone()))
                        .collect(),
                ),
            );
        }
        if let Some(ref ud) = self.userdata {
            m.insert("userdata".into(), ud.clone());
        }
        Value::Object(m)
    }
}

#[derive(Debug, Clone)]
pub struct ProjectFilterElt {
    pub pattern: Regex,
    pub make_active: bool,
}

#[derive(Debug, Clone, Default)]
struct ImportFilter {
    name_allowlist: Option<Vec<String>>,
    name_blocklist: Option<Vec<String>>,
    path_allowlist: Option<Vec<String>>,
    path_blocklist: Option<Vec<String>>,
}

impl ImportFilter {
    fn allows(&self, name: &str, path: &str) -> bool {
        if let Some(ref allow) = self.name_allowlist
            && !allow.iter().any(|x| x == name)
        {
            return false;
        }
        if let Some(ref block) = self.name_blocklist
            && block.iter().any(|x| x == name)
        {
            return false;
        }
        if let Some(ref allow) = self.path_allowlist
            && !allow.iter().any(|x| x == path)
        {
            return false;
        }
        if let Some(ref block) = self.path_blocklist
            && block.iter().any(|x| x == path)
        {
            return false;
        }
        true
    }
}

#[derive(Debug, Clone)]
pub struct Manifest {
    pub path: Option<PathBuf>,
    pub projects: Vec<Project>,
    pub group_filter: Vec<String>,
    pub disabled_groups: HashSet<String>,
    pub project_filter: Vec<ProjectFilterElt>,
    pub has_imports: bool,
    pub self_path_from_yaml: Option<String>,
}

fn native_path(p: PathBuf) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().replace('/', "\\"))
    } else {
        p
    }
}

pub fn is_group(raw: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    if raw.starts_with('+') || raw.starts_with('-') {
        return false;
    }
    !raw.chars()
        .any(|c| c.is_whitespace() || c == ',' || c == ':')
}

fn value_to_group_str(v: &Value) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i < 0 {
                    return Err(format!("invalid group \"{i}\""));
                }
                Ok(i.to_string())
            } else if let Some(f) = n.as_f64() {
                if f < 0.0 {
                    return Err(format!("invalid group \"{f}\""));
                }
                Ok(f.to_string())
            } else {
                Err(format!("invalid group \"{v}\""))
            }
        }
        _ => Err(format!("invalid group \"{v}\"")),
    }
}

fn value_to_rev_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => v.to_string(),
    }
}

fn parse_group_filter_items(items: &[Value]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for v in items {
        let s = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => return Err(format!("invalid group-filter item \"{v}\"")),
        };
        if s.len() < 2 || (!s.starts_with('+') && !s.starts_with('-')) {
            return Err(format!(
                "manifest group filter contains invalid item \"{s}\"; this must begin with \"+\" or \"-\""
            ));
        }
        let grp = &s[1..];
        if !is_group(grp) {
            return Err(format!(
                "manifest group filter contains invalid group \"{grp}\""
            ));
        }
        out.push(s);
    }
    Ok(out)
}

fn apply_group_filter(disabled: &mut HashSet<String>, filter: &[String]) {
    for item in filter {
        if let Some(g) = item.strip_prefix('-') {
            disabled.insert(g.to_string());
        } else if let Some(g) = item.strip_prefix('+') {
            disabled.remove(g);
        }
    }
}

fn parse_project_filter(opt: Option<&str>) -> Result<Vec<ProjectFilterElt>, String> {
    let Some(raw) = opt else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for part in raw.split(',') {
        let elt = part.trim();
        if elt.is_empty() {
            continue;
        }
        let make_active = if elt.starts_with('+') {
            true
        } else if elt.starts_with('-') {
            false
        } else {
            return Err(format!(
                "invalid \"manifest.project-filter\" option value \"{raw}\": element \"{elt}\" does not start with \"+\" or \"-\""
            ));
        };
        if elt.len() == 1 {
            return Err(format!(
                "invalid \"manifest.project-filter\" option value \"{raw}\": a bare \"+\" or \"-\" contains no regular expression"
            ));
        }
        let pattern = Regex::new(&elt[1..]).map_err(|e| {
            format!(
                "invalid \"manifest.project-filter\" option value \"{raw}\": invalid regular expression \"{}\": {e}",
                &elt[1..]
            )
        })?;
        out.push(ProjectFilterElt {
            pattern,
            make_active,
        });
    }
    Ok(out)
}

fn parse_west_commands_val(v: Option<&Value>) -> Vec<String> {
    match v {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_submodules_val(v: Option<&Value>) -> Result<Submodules, String> {
    match v {
        None | Some(Value::Null) => Ok(Submodules::Bool(false)),
        Some(Value::Bool(b)) => Ok(Submodules::Bool(*b)),
        Some(Value::Array(arr)) => {
            let mut out = Vec::new();
            for item in arr {
                let Some(obj) = item.as_object() else {
                    return Err(format!("invalid submodule entry: {item}"));
                };
                let Some(path) = obj.get("path").and_then(Value::as_str) else {
                    return Err("submodule entry requires a 'path' string".into());
                };
                let name = obj.get("name").and_then(Value::as_str).map(String::from);
                out.push(SubmoduleSpec {
                    path: path.to_string(),
                    name,
                });
            }
            Ok(Submodules::List(out))
        }
        Some(other) => Err(format!("invalid submodules value: {other}")),
    }
}

fn parse_str_or_list(v: Option<&Value>) -> Option<Vec<String>> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(vec![s.clone()]),
        Some(Value::Array(a)) => Some(
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect(),
        ),
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct ImportSpec {
    file: String,
    path_prefix: Option<PathBuf>,
    filter: ImportFilter,
}

fn extract_import_specs(val: &Value, default_file: &str) -> Result<Vec<ImportSpec>, String> {
    match val {
        Value::Bool(false) | Value::Null => Ok(Vec::new()),
        Value::Bool(true) => Ok(vec![ImportSpec {
            file: default_file.to_string(),
            path_prefix: None,
            filter: ImportFilter::default(),
        }]),
        Value::String(s) => Ok(vec![ImportSpec {
            file: s.clone(),
            path_prefix: None,
            filter: ImportFilter::default(),
        }]),
        Value::Array(arr) => {
            let mut out = Vec::new();
            for item in arr {
                out.extend(extract_import_specs(item, default_file)?);
            }
            Ok(out)
        }
        Value::Object(m) => {
            let file = m
                .get("file")
                .and_then(Value::as_str)
                .unwrap_or(default_file)
                .to_string();
            let path_prefix = m
                .get("path-prefix")
                .and_then(Value::as_str)
                .map(PathBuf::from);
            let filter = ImportFilter {
                name_allowlist: parse_str_or_list(m.get("name-allowlist")),
                name_blocklist: parse_str_or_list(m.get("name-blocklist")),
                path_allowlist: parse_str_or_list(m.get("path-allowlist")),
                path_blocklist: parse_str_or_list(m.get("path-blocklist")),
            };
            Ok(vec![ImportSpec {
                file,
                path_prefix,
                filter,
            }])
        }
        other => Err(format!("invalid import value: {other}")),
    }
}

fn is_yml_path(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()), Some("yml" | "yaml"))
}

pub fn manifest_path(topdir: &Path, config: &Configuration) -> Result<PathBuf, String> {
    let mpath = config
        .get("manifest.path", ConfigFile::Local)
        .ok_or_else(|| "no local manifest.path option".to_string())?;
    let mfile = config
        .get("manifest.file", ConfigFile::All)
        .unwrap_or_else(|| "west.yml".to_string());
    let full = topdir.join(mpath).join(mfile);
    if !full.is_file() {
        return Err(format!("manifest file not found: {}", full.display()));
    }
    Ok(full)
}

impl Manifest {
    pub fn from_topdir(
        topdir: &Path,
        config: &Configuration,
        import_flags: ImportFlag,
    ) -> Result<Self, String> {
        let mpath_rel = config
            .get("manifest.path", ConfigFile::Local)
            .ok_or_else(|| "no local manifest.path option".to_string())?;
        let mfile = config
            .get("manifest.file", ConfigFile::All)
            .unwrap_or_else(|| "west.yml".to_string());
        let full = topdir.join(&mpath_rel).join(&mfile);
        let raw = fs::read_to_string(&full)
            .map_err(|e| format!("cannot read manifest {}: {e}", full.display()))?;
        Self::load_internal(
            &raw,
            Some(topdir),
            Some(&full),
            Some(&mpath_rel),
            Some(config),
            import_flags,
        )
    }

    fn load_internal(
        raw_yaml: &str,
        topdir: Option<&Path>,
        manifest_file: Option<&Path>,
        manifest_rel_dir: Option<&str>,
        config: Option<&Configuration>,
        import_flags: ImportFlag,
    ) -> Result<Self, String> {
        let mut val = Value::String(raw_yaml.to_string());
        let validated = validate_rs::port::validate(&mut val)?;
        let mf_obj = validated
            .get("manifest")
            .and_then(Value::as_object)
            .ok_or_else(|| "manifest data contains no \"manifest\" key".to_string())?;

        let self_obj = mf_obj.get("self").and_then(Value::as_object);
        let self_path_from_yaml = self_obj
            .and_then(|s| s.get("path"))
            .and_then(Value::as_str)
            .map(String::from);

        let mp_path = manifest_rel_dir
            .map(String::from)
            .or_else(|| self_path_from_yaml.clone())
            .unwrap_or_else(|| "manifest".to_string());
        let mp_abspath = topdir.map(|td| native_path(td.join(&mp_path)));
        let mp_west_commands =
            parse_west_commands_val(self_obj.and_then(|s| s.get("west-commands")));
        let mp_userdata = self_obj.and_then(|s| s.get("userdata")).cloned();

        let manifest_project = Project {
            name: "manifest".to_string(),
            is_manifest_project: true,
            description: None,
            url: None,
            revision: "HEAD".to_string(),
            path: mp_path.clone(),
            abspath: mp_abspath.clone(),
            clone_depth: None,
            submodules: Submodules::Bool(false),
            west_commands: mp_west_commands,
            groups: Vec::new(),
            userdata: mp_userdata,
        };

        let mut projects: Vec<Project> = vec![manifest_project];
        let mut seen_names: HashSet<String> = HashSet::new();
        seen_names.insert("manifest".to_string());
        let mut seen_paths: HashSet<PathBuf> = HashSet::new();
        if let Some(ref ap) = mp_abspath {
            seen_paths.insert(ap.clone());
        }
        let mut group_filter: Vec<String> = Vec::new();
        let mut has_imports = false;

        let base_dir = manifest_file
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or(mp_abspath.clone());

        let mut load_ctx = LoadCtx {
            topdir: topdir.map(Path::to_path_buf),
            import_flags,
            projects: &mut projects,
            seen_names: &mut seen_names,
            seen_paths: &mut seen_paths,
            group_filter: &mut group_filter,
            has_imports: &mut has_imports,
        };

        load_manifest_obj(mf_obj, base_dir.as_deref(), None, &[], &mut load_ctx, 0)?;

        // Merge config manifest.group-filter on top of manifest group-filter.
        let mut disabled_groups = HashSet::new();
        apply_group_filter(&mut disabled_groups, &group_filter);
        if let Some(cfg) = config
            && let Some(cfg_gf) = cfg.get("manifest.group-filter", ConfigFile::All)
        {
            let cfg_items: Vec<Value> = cfg_gf
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_string()))
                .collect();
            let parsed = parse_group_filter_items(&cfg_items)?;
            apply_group_filter(&mut disabled_groups, &parsed);
        }

        let project_filter = parse_project_filter(
            config
                .and_then(|c| c.get("manifest.project-filter", ConfigFile::All))
                .as_deref(),
        )?;

        Ok(Self {
            path: manifest_file.map(Path::to_path_buf),
            projects,
            group_filter,
            disabled_groups,
            project_filter,
            has_imports,
            self_path_from_yaml,
        })
    }

    pub fn is_active(&self, project: &Project) -> bool {
        if project.is_manifest_project {
            return true;
        }
        let mut active = if project.groups.is_empty() {
            true
        } else {
            project
                .groups
                .iter()
                .any(|g| !self.disabled_groups.contains(g))
        };
        for elt in &self.project_filter {
            if elt.pattern.is_match(&project.name) {
                active = elt.make_active;
            }
        }
        active
    }

    pub fn get_projects(
        &self,
        names: &[String],
        allow_paths: bool,
        only_cloned: bool,
    ) -> Result<Vec<&Project>, String> {
        if names.is_empty() {
            return Ok(self
                .projects
                .iter()
                .filter(|p| !only_cloned || p.is_cloned())
                .collect());
        }
        let mut out = Vec::new();
        let mut unknown = Vec::new();
        let cwd = std::env::current_dir().ok();
        for name in names {
            if let Some(p) = self.projects.iter().find(|p| p.name == *name) {
                if !only_cloned || p.is_cloned() {
                    out.push(p);
                }
                continue;
            }
            if allow_paths {
                let candidate = Path::new(name);
                let resolved = if candidate.is_absolute() {
                    Some(candidate.to_path_buf())
                } else {
                    cwd.as_ref().map(|c| c.join(candidate))
                };
                if let Some(p) = self.projects.iter().find(|p| {
                    p.path == *name
                        || resolved
                            .as_ref()
                            .zip(p.abspath.as_ref())
                            .is_some_and(|(r, a)| {
                                r.canonicalize().ok() == a.canonicalize().ok() && r.exists()
                            })
                }) {
                    if !only_cloned || p.is_cloned() {
                        out.push(p);
                    }
                    continue;
                }
            }
            unknown.push(name.clone());
        }
        if !unknown.is_empty() {
            return Err(format!(
                "unknown project name/path: {}\n  Hint: use \"west list\" to list all projects.",
                unknown.join(", ")
            ));
        }
        Ok(out)
    }

    pub fn as_dict(&self, freeze: bool, active_only: bool) -> Result<Value, String> {
        let mut mf = Map::new();
        mf.insert("version".into(), Value::String(SCHEMA_VERSION.to_string()));
        let mut proj_list = Vec::new();
        for p in self.projects.iter().skip(1) {
            if active_only && !self.is_active(p) {
                continue;
            }
            let frozen_sha = if freeze {
                Some(
                    p.sha("HEAD")
                        .map_err(|e| format!("cannot freeze project {}: {e}", p.name))?,
                )
            } else {
                None
            };
            proj_list.push(p.as_dict(frozen_sha));
        }
        mf.insert("projects".into(), Value::Array(proj_list));
        if !self.group_filter.is_empty() {
            mf.insert(
                "group-filter".into(),
                Value::Array(
                    self.group_filter
                        .iter()
                        .map(|g| Value::String(g.clone()))
                        .collect(),
                ),
            );
        }
        let mp = &self.projects[MANIFEST_PROJECT_INDEX];
        let mut self_map = Map::new();
        self_map.insert("path".into(), Value::String(mp.path.clone()));
        if !mp.west_commands.is_empty() {
            if mp.west_commands.len() == 1 {
                self_map.insert(
                    "west-commands".into(),
                    Value::String(mp.west_commands[0].clone()),
                );
            } else {
                self_map.insert(
                    "west-commands".into(),
                    Value::Array(
                        mp.west_commands
                            .iter()
                            .map(|s| Value::String(s.clone()))
                            .collect(),
                    ),
                );
            }
        }
        if let Some(ref ud) = mp.userdata {
            self_map.insert("userdata".into(), ud.clone());
        }
        mf.insert("self".into(), Value::Object(self_map));

        let mut root = Map::new();
        root.insert("manifest".into(), Value::Object(mf));
        Ok(Value::Object(root))
    }
}

struct LoadCtx<'a> {
    topdir: Option<PathBuf>,
    import_flags: ImportFlag,
    projects: &'a mut Vec<Project>,
    seen_names: &'a mut HashSet<String>,
    seen_paths: &'a mut HashSet<PathBuf>,
    group_filter: &'a mut Vec<String>,
    has_imports: &'a mut bool,
}

fn load_manifest_obj(
    mf_obj: &Map<String, Value>,
    self_base_dir: Option<&Path>,
    path_prefix: Option<&Path>,
    filters: &[ImportFilter],
    ctx: &mut LoadCtx<'_>,
    depth: usize,
) -> Result<(), String> {
    if depth > 32 {
        return Err("manifest import recursion depth exceeded".into());
    }

    // 1. Load self: import: first (west loads self imports before this manifest's own projects)
    if let Some(self_obj) = mf_obj.get("self").and_then(Value::as_object)
        && let Some(imp_val) = self_obj.get("import")
        && !imp_val.is_null()
        && imp_val != &Value::Bool(false)
    {
        *ctx.has_imports = true;
        if ctx.import_flags != ImportFlag::Ignore {
            let specs = extract_import_specs(imp_val, "west.yml")?;
            if let Some(base) = self_base_dir {
                for spec in specs {
                    let target = base.join(&spec.file);
                    let next_prefix = match (path_prefix, spec.path_prefix.as_deref()) {
                        (Some(a), Some(b)) => Some(a.join(b)),
                        (Some(a), None) => Some(a.to_path_buf()),
                        (None, Some(b)) => Some(b.to_path_buf()),
                        (None, None) => None,
                    };
                    let mut next_filters = filters.to_vec();
                    next_filters.push(spec.filter);

                    let files = collect_fs_import_files(&target)?;
                    for f in files {
                        let raw = fs::read_to_string(&f)
                            .map_err(|e| format!("cannot import {}: {e}", f.display()))?;
                        let mut v = Value::String(raw);
                        let sub = validate_rs::port::validate(&mut v)?;
                        let Some(sub_mf) = sub.get("manifest").and_then(Value::as_object) else {
                            continue;
                        };
                        load_manifest_obj(
                            sub_mf,
                            f.parent(),
                            next_prefix.as_deref(),
                            &next_filters,
                            ctx,
                            depth + 1,
                        )?;
                    }
                }
            }
        }
    }

    // 2. Parse remotes & defaults
    let mut remotes: HashMap<String, Remote> = HashMap::new();
    if let Some(arr) = mf_obj.get("remotes").and_then(Value::as_array) {
        for r in arr {
            let Some(m) = r.as_object() else { continue };
            let name = m
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "remote missing name".to_string())?;
            let url_base = m
                .get("url-base")
                .and_then(Value::as_str)
                .ok_or_else(|| "remote missing url-base".to_string())?;
            if remotes.contains_key(name) {
                return Err(format!("duplicate remote name \"{name}\""));
            }
            remotes.insert(
                name.to_string(),
                Remote {
                    url_base: url_base.to_string(),
                },
            );
        }
    }

    let defaults = if let Some(d) = mf_obj.get("defaults").and_then(Value::as_object) {
        let remote = d.get("remote").and_then(Value::as_str).map(String::from);
        if let Some(ref rname) = remote
            && !remotes.contains_key(rname)
        {
            return Err(format!("default remote \"{rname}\" is not defined"));
        }
        let revision = d
            .get("revision")
            .map(value_to_rev_str)
            .unwrap_or_else(|| DEFAULT_REV.to_string());
        Defaults { remote, revision }
    } else {
        Defaults {
            remote: None,
            revision: DEFAULT_REV.to_string(),
        }
    };

    // 3. Parse group-filter
    if let Some(arr) = mf_obj.get("group-filter").and_then(Value::as_array) {
        let items = parse_group_filter_items(arr)?;
        ctx.group_filter.extend(items);
    }

    // 4. Parse projects
    if let Some(arr) = mf_obj.get("projects").and_then(Value::as_array) {
        for pval in arr {
            let Some(pm) = pval.as_object() else { continue };
            let name = pm
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "project missing name".to_string())?
                .to_string();
            if name == "manifest" {
                return Err("no project can be named \"manifest\"".into());
            }
            if name.contains('/') || name.contains('\\') {
                return Err(format!(
                    "invalid project name \"{name}\": cannot contain '/' or '\\'"
                ));
            }
            let raw_path = pm
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or(&name)
                .to_string();
            if Path::new(&raw_path).is_absolute() {
                return Err(format!(
                    "project \"{name}\" has absolute path \"{raw_path}\""
                ));
            }
            let rel_path_buf = match path_prefix {
                Some(pref) => pref.join(&raw_path),
                None => PathBuf::from(&raw_path),
            };
            let rel_path = rel_path_buf.to_string_lossy().replace('\\', "/");

            if !filters.iter().all(|f| f.allows(&name, &rel_path)) {
                continue;
            }
            if ctx.seen_names.contains(&name) {
                continue;
            }

            let explicit_remote = pm.get("remote").and_then(Value::as_str).map(String::from);
            let explicit_url = pm.get("url").and_then(Value::as_str).map(String::from);
            let repo_path = pm
                .get("repo-path")
                .and_then(Value::as_str)
                .map(String::from);

            if explicit_remote.is_some() && explicit_url.is_some() {
                return Err(format!("project \"{name}\" has both remote and url"));
            }
            if repo_path.is_some() && explicit_url.is_some() {
                return Err(format!("project \"{name}\" has both repo-path and url"));
            }

            let url = if let Some(u) = explicit_url {
                u
            } else {
                let rname = explicit_remote
                    .or_else(|| defaults.remote.clone())
                    .ok_or_else(|| {
                        format!("project \"{name}\" has no url, no remote, and no default remote")
                    })?;
                let remote = remotes
                    .get(&rname)
                    .ok_or_else(|| format!("project \"{name}\" uses unknown remote \"{rname}\""))?;
                let rpath = repo_path.as_deref().unwrap_or(&name);
                format!("{}/{}", remote.url_base.trim_end_matches('/'), rpath)
            };

            let abspath = if let Some(ref td) = ctx.topdir {
                let ap = native_path(td.join(&rel_path_buf));
                let escapes = util_rs::port::escapes_directory(
                    Value::String(ap.to_string_lossy().into_owned()),
                    Value::String(td.to_string_lossy().into_owned()),
                )
                .unwrap_or(false);
                if escapes {
                    return Err(format!(
                        "project \"{name}\" path \"{rel_path}\" escapes topdir"
                    ));
                }
                let west_dir_path = td.join(".west");
                let in_west = !util_rs::port::escapes_directory(
                    Value::String(ap.to_string_lossy().into_owned()),
                    Value::String(west_dir_path.to_string_lossy().into_owned()),
                )
                .unwrap_or(true);
                if in_west {
                    return Err(format!(
                        "project \"{name}\" path \"{rel_path}\" cannot be inside .west"
                    ));
                }
                if ctx.seen_paths.contains(&ap) {
                    return Err(format!(
                        "project \"{name}\" has duplicate path \"{rel_path}\""
                    ));
                }
                ctx.seen_paths.insert(ap.clone());
                Some(ap)
            } else {
                None
            };

            let revision = pm
                .get("revision")
                .map(value_to_rev_str)
                .unwrap_or_else(|| defaults.revision.clone());
            let description = pm
                .get("description")
                .and_then(Value::as_str)
                .map(String::from);
            let clone_depth = pm.get("clone-depth").and_then(Value::as_i64);
            let submodules = parse_submodules_val(pm.get("submodules"))?;
            let west_commands = parse_west_commands_val(pm.get("west-commands"));
            let userdata = pm.get("userdata").cloned();
            let mut groups = Vec::new();
            if let Some(garr) = pm.get("groups").and_then(Value::as_array) {
                for gv in garr {
                    let gs = value_to_group_str(gv)?;
                    if !is_group(&gs) {
                        return Err(format!("project \"{name}\" has invalid group \"{gs}\""));
                    }
                    groups.push(gs);
                }
            }

            let proj = Project {
                name: name.clone(),
                is_manifest_project: false,
                description,
                url: Some(url),
                revision,
                path: rel_path,
                abspath: abspath.clone(),
                clone_depth,
                submodules,
                west_commands,
                groups,
                userdata,
            };

            ctx.seen_names.insert(name);
            ctx.projects.push(proj);

            // Handle project-level `import:` from git `refs/heads/manifest-rev`
            if let Some(imp_val) = pm.get("import")
                && !imp_val.is_null()
                && imp_val != &Value::Bool(false)
            {
                *ctx.has_imports = true;
                if ctx.import_flags == ImportFlag::Default
                    && let Some(ref repo_dir) = abspath
                    && git::is_git_repo(repo_dir)
                {
                    let specs = extract_import_specs(imp_val, "west.yml")?;
                    for spec in specs {
                        let next_prefix = match (path_prefix, spec.path_prefix.as_deref()) {
                            (Some(a), Some(b)) => Some(a.join(b)),
                            (Some(a), None) => Some(a.to_path_buf()),
                            (None, Some(b)) => Some(b.to_path_buf()),
                            (None, None) => None,
                        };
                        let mut next_filters = filters.to_vec();
                        next_filters.push(spec.filter);

                        let contents = read_git_import_contents(repo_dir, &spec.file)?;
                        for raw in contents {
                            let mut v = Value::String(raw);
                            let sub = validate_rs::port::validate(&mut v)?;
                            let Some(sub_mf) = sub.get("manifest").and_then(Value::as_object)
                            else {
                                continue;
                            };
                            load_manifest_obj(
                                sub_mf,
                                None,
                                next_prefix.as_deref(),
                                &next_filters,
                                ctx,
                                depth + 1,
                            )?;
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

fn collect_fs_import_files(target: &Path) -> Result<Vec<PathBuf>, String> {
    if target.is_file() {
        return Ok(vec![target.to_path_buf()]);
    }
    if target.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(target)
            .map_err(|e| format!("cannot read import directory {}: {e}", target.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_yml_path(p))
            .collect();
        files.sort();
        return Ok(files);
    }
    Err(format!("cannot import {}: not found", target.display()))
}

fn read_git_import_contents(repo: &Path, path: &str) -> Result<Vec<String>, String> {
    let ptype = git::ls_tree_type(repo, path, QUAL_MANIFEST_REV_BRANCH)?
        .ok_or_else(|| format!("cannot import \"{path}\" from {}", repo.display()))?;
    if ptype == "blob" {
        Ok(vec![git::read_at(repo, path, QUAL_MANIFEST_REV_BRANCH)?])
    } else if ptype == "tree" {
        let mut names = git::ls_tree_names(repo, path, QUAL_MANIFEST_REV_BRANCH)?;
        names.sort();
        let mut out = Vec::new();
        for name in names {
            if is_yml_path(Path::new(&name)) {
                let full = format!("{}/{}", path.trim_end_matches('/'), name);
                out.push(git::read_at(repo, &full, QUAL_MANIFEST_REV_BRANCH)?);
            }
        }
        Ok(out)
    } else {
        Err(format!(
            "unsupported git object type \"{ptype}\" for \"{path}\""
        ))
    }
}
