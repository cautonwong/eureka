//! `hx cbb resolve`: minimal CBB version solver over a module registry.
//!
//! Not a west built-in; this is the hx Phase 0 solver entry point
//! (dual-ecosystem registry RFC, EdgeC #647). It reads a registry
//! checkout in the module-registry layout (`registry/<kind>/cbb-*.yaml`
//! entries plus `boms/<version>/bom.yaml`) and resolves one version per
//! CBB:
//!
//! - BOM `components` pin an exact version+commit; the pin must match a
//!   registered release exactly.
//! - `--require cbb-x[@constraint]` and registry `requires` entries add
//!   version constraints (`==`, `>=`, `<=`, `>`, `<`, `!=`, comma-AND,
//!   bare version = exact, `*` = any). `requires` entries may be plain
//!   ids, `id@constraint` strings, or `{cbb: id, version: constraint}`
//!   maps; unknown shapes are errors.
//! - Unpinned CBBs resolve to the highest `released` version satisfying
//!   every constraint. Candidate/deprecated releases are only usable
//!   when pinned by the BOM.
//! - Diamond dependencies are hard-blocked: if no single version of a
//!   CBB satisfies all constraints (e.g. two paths demand different
//!   exact versions), resolution fails naming every demander.
//! - BOM `overrides` are checked before solving: an override whose
//!   `expires` date is in the past, or whose `expires_bom` is older
//!   than the BOM being resolved, fails the resolution (expired
//!   overrides are red, same rule as module-registry CI).
//!
//! Everything is fail-closed: unknown CBBs, unknown versions, commit
//! mismatches, requires cycles, and malformed registry/BOM files are
//! errors, never silently skipped.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use protocol_schema::adapters::yaml_parser::parse_yaml;
use serde_json::Value;

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;
use crate::cli::west::yaml_io;

use super::build_cmd;

#[derive(Debug, Clone)]
struct Release {
    version: String,
    commit: String,
    status: String,
}

#[derive(Debug, Clone)]
struct CbbEntry {
    id: String,
    source_repo: String,
    source_path: String,
    requires: Vec<Demand>,
    releases: Vec<Release>,
}

/// One version demand on a CBB, with who demanded it (for diagnostics).
#[derive(Debug, Clone)]
struct Demand {
    cbb: String,
    constraint: Constraint,
    /// Pinned commit (BOM components only); must match the release.
    commit: Option<String>,
    from: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Constraint(Vec<(Op, String)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Ge => ">=",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Lt => "<",
        }
    }
}

impl Constraint {
    fn any() -> Self {
        Constraint(Vec::new())
    }

    fn exact(version: &str) -> Self {
        Constraint(vec![(Op::Eq, version.to_string())])
    }

    fn parse(raw: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        for part in raw.split(',') {
            let part = part.trim();
            if part.is_empty() || part == "*" {
                continue;
            }
            let (op, version) = if let Some(v) = part.strip_prefix("==") {
                (Op::Eq, v)
            } else if let Some(v) = part.strip_prefix("!=") {
                (Op::Ne, v)
            } else if let Some(v) = part.strip_prefix(">=") {
                (Op::Ge, v)
            } else if let Some(v) = part.strip_prefix("<=") {
                (Op::Le, v)
            } else if let Some(v) = part.strip_prefix('>') {
                (Op::Gt, v)
            } else if let Some(v) = part.strip_prefix('<') {
                (Op::Lt, v)
            } else if let Some(v) = part.strip_prefix('=') {
                (Op::Eq, v)
            } else {
                (Op::Eq, part)
            };
            let version = version.trim();
            if version.is_empty() {
                return Err(format!("empty version in constraint \"{raw}\""));
            }
            parts.push((op, version.to_string()));
        }
        Ok(Constraint(parts))
    }

    fn satisfied_by(&self, version: &str) -> bool {
        self.0.iter().all(|(op, want)| {
            let ord = compare_versions(version, want);
            match op {
                Op::Eq => ord == std::cmp::Ordering::Equal,
                Op::Ne => ord != std::cmp::Ordering::Equal,
                Op::Ge => ord != std::cmp::Ordering::Less,
                Op::Le => ord != std::cmp::Ordering::Greater,
                Op::Gt => ord == std::cmp::Ordering::Greater,
                Op::Lt => ord == std::cmp::Ordering::Less,
            }
        })
    }

    fn describe(&self) -> String {
        if self.0.is_empty() {
            return "*".to_string();
        }
        self.0
            .iter()
            .map(|(op, v)| format!("{}{v}", op.as_str()))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Dotted-version compare: numeric segments compare numerically
/// (`2026.12` > `2026.9`), missing segments count as 0.
fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let a_parts: Vec<&str> = a.split('.').collect();
    let b_parts: Vec<&str> = b.split('.').collect();
    for i in 0..a_parts.len().max(b_parts.len()) {
        let x = a_parts.get(i).copied().unwrap_or("0");
        let y = b_parts.get(i).copied().unwrap_or("0");
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(xn), Ok(yn)) => xn.cmp(&yn),
            _ => x.cmp(y),
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

struct Bom {
    id: String,
    version: String,
    components: Vec<Demand>,
    overrides: Vec<Value>,
}

#[derive(Debug)]
struct Resolved {
    cbb: String,
    version: String,
    commit: String,
    status: String,
    source_repo: String,
    source_path: String,
    required_by: BTreeSet<String>,
}

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        if let Some(h) = help::builtin_command_help("cbb") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    match args[0].as_str() {
        "resolve" => run_resolve(ctx, &args[1..]),
        other => {
            ctx.log.err(
                &format!("hx cbb: unknown subcommand \"{other}\" (expected resolve)"),
                true,
            );
            ExitCode::from(2)
        }
    }
}

fn run_resolve(ctx: &WestContext, args: &[String]) -> ExitCode {
    let mut registry = PathBuf::from(".");
    let mut bom_arg: Option<String> = None;
    let mut requires: Vec<String> = Vec::new();
    let mut today: Option<String> = None;
    let mut output: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut take_value = |name: &str| -> Result<String, String> {
            if let Some(v) = arg.strip_prefix(&format!("{name}=")) {
                return Ok(v.to_string());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("{name} requires a value"))
        };
        let parsed = match arg.split('=').next().unwrap_or(arg) {
            "-h" | "--help" => {
                if let Some(h) = help::builtin_command_help("cbb") {
                    print!("{h}");
                }
                return ExitCode::SUCCESS;
            }
            "--registry" => take_value("--registry").map(|v| registry = PathBuf::from(v)),
            "--bom" => take_value("--bom").map(|v| bom_arg = Some(v)),
            "--require" => take_value("--require").map(|v| requires.push(v)),
            "--today" => take_value("--today").map(|v| today = Some(v)),
            "--output" | "-o" => take_value("--output").map(|v| output = Some(PathBuf::from(v))),
            other => Err(format!("unknown argument \"{other}\"")),
        };
        if let Err(e) = parsed {
            ctx.log.err(&format!("hx cbb resolve: {e}"), true);
            return ExitCode::from(2);
        }
        i += 1;
    }

    let Some(bom_arg) = bom_arg else {
        ctx.log
            .err("hx cbb resolve: missing required `--bom <path|version>`", true);
        return ExitCode::from(2);
    };
    let today = today.unwrap_or_else(build_cmd::utc_today);
    if !is_date(&today) {
        ctx.log.err(
            &format!("hx cbb resolve: --today \"{today}\" is not a YYYY-MM-DD date"),
            true,
        );
        return ExitCode::from(2);
    }

    let mut root_demands = Vec::new();
    for req in &requires {
        match parse_require(req) {
            Ok(d) => root_demands.push(d),
            Err(e) => {
                ctx.log.err(&format!("hx cbb resolve: {e}"), true);
                return ExitCode::from(2);
            }
        }
    }

    let bom_path = resolve_bom_path(&registry, &bom_arg);
    match resolve(&registry, &bom_path, &root_demands, &today) {
        Ok(record) => {
            let text = yaml_io::dump_yaml(&record);
            match output {
                Some(path) => match fs::write(&path, text) {
                    Ok(()) => {
                        ctx.log
                            .inf(&format!("=== wrote {}", path.display()), false);
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        ctx.log.err(
                            &format!("hx cbb resolve: cannot write {}: {e}", path.display()),
                            true,
                        );
                        ExitCode::from(1)
                    }
                },
                None => {
                    print!("{text}");
                    ExitCode::SUCCESS
                }
            }
        }
        Err(e) => {
            ctx.log.err(&format!("hx cbb resolve: {e}"), true);
            ExitCode::from(1)
        }
    }
}

fn resolve_bom_path(registry: &Path, bom_arg: &str) -> PathBuf {
    let direct = PathBuf::from(bom_arg);
    if direct.is_file() {
        return direct;
    }
    // `--bom 2026.12` means <registry>/boms/2026.12/bom.yaml.
    registry.join("boms").join(bom_arg).join("bom.yaml")
}

fn parse_require(raw: &str) -> Result<Demand, String> {
    let (cbb, constraint) = match raw.split_once('@') {
        Some((cbb, c)) => (cbb.trim(), Constraint::parse(c)?),
        None => (raw.trim(), Constraint::any()),
    };
    if cbb.is_empty() {
        return Err(format!("empty CBB id in --require \"{raw}\""));
    }
    Ok(Demand {
        cbb: cbb.to_string(),
        constraint,
        commit: None,
        from: "--require".to_string(),
    })
}

/// Load registry + BOM, check overrides, solve. Returns the resolution
/// record as a YAML-ready value.
fn resolve(
    registry_root: &Path,
    bom_path: &Path,
    root_demands: &[Demand],
    today: &str,
) -> Result<Value, String> {
    let registry = load_registry(registry_root)?;
    let bom = load_bom(bom_path)?;
    check_overrides(&bom, &registry, today)?;

    let mut demands: Vec<Demand> = bom.components.clone();
    demands.extend(root_demands.iter().cloned());

    // Fixpoint: choosing versions expands `requires`, which adds demands
    // that may change earlier choices. Iterate until demands stabilize.
    for _round in 0..64 {
        let resolved = solve_once(&registry, &demands)?;
        let mut expanded = bom.components.clone();
        expanded.extend(root_demands.iter().cloned());
        for entry_id in resolved.keys() {
            let entry = &registry[entry_id];
            for req in &entry.requires {
                let mut demand = req.clone();
                demand.from = entry_id.clone();
                expanded.push(demand);
            }
        }
        if same_demands(&demands, &expanded) {
            break;
        }
        demands = expanded;
    }
    // Final solve against the stabilized demand set (also the error
    // surface for conflicts discovered in the last expansion).
    let resolved = solve_once(&registry, &demands)?;
    check_acyclic(&registry, &resolved)?;

    let resolved_list: Vec<Value> = resolved
        .values()
        .map(|r| {
            serde_json::json!({
                "cbb": r.cbb,
                "version": r.version,
                "commit": r.commit,
                "status": r.status,
                "source-repo": r.source_repo,
                "source-path": r.source_path,
                "required-by": r.required_by.iter().collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(serde_json::json!({
        "resolution-version": 1,
        "generated-by": "hx",
        "bom": { "id": bom.id, "version": bom.version },
        "resolved": resolved_list,
        "overrides-checked": bom.overrides.len(),
    }))
}

fn same_demands(a: &[Demand], b: &[Demand]) -> bool {
    let key = |d: &Demand| {
        (
            d.cbb.clone(),
            d.constraint.describe(),
            d.commit.clone(),
            d.from.clone(),
        )
    };
    let mut ka: Vec<_> = a.iter().map(key).collect();
    let mut kb: Vec<_> = b.iter().map(key).collect();
    ka.sort();
    kb.sort();
    ka == kb
}

/// One solving pass over a fixed demand set.
fn solve_once(
    registry: &BTreeMap<String, CbbEntry>,
    demands: &[Demand],
) -> Result<BTreeMap<String, Resolved>, String> {
    let mut by_cbb: BTreeMap<&str, Vec<&Demand>> = BTreeMap::new();
    for demand in demands {
        by_cbb.entry(demand.cbb.as_str()).or_default().push(demand);
    }

    let mut resolved = BTreeMap::new();
    for (cbb, cbb_demands) in by_cbb {
        let entry = registry.get(cbb).ok_or_else(|| {
            let from: Vec<&str> = cbb_demands.iter().map(|d| d.from.as_str()).collect();
            format!("unknown CBB {cbb} (demanded by {})", from.join(", "))
        })?;

        let pinned_commits: BTreeSet<&str> = cbb_demands
            .iter()
            .filter_map(|d| d.commit.as_deref())
            .collect();
        if pinned_commits.len() > 1 {
            return Err(format!(
                "diamond conflict on {cbb}: pinned to multiple commits {}",
                pinned_commits.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        let pinned_commit = pinned_commits.into_iter().next();

        let satisfying: Vec<&Release> = entry
            .releases
            .iter()
            .filter(|r| {
                cbb_demands
                    .iter()
                    .all(|d| d.constraint.satisfied_by(&r.version))
            })
            .collect();
        if satisfying.is_empty() {
            let detail: Vec<String> = cbb_demands
                .iter()
                .map(|d| format!("{} (from {})", d.constraint.describe(), d.from))
                .collect();
            let available: Vec<&str> =
                entry.releases.iter().map(|r| r.version.as_str()).collect();
            return Err(format!(
                "diamond conflict on {cbb}: no single version satisfies {}; registered versions: {}",
                detail.join(", "),
                available.join(", ")
            ));
        }

        // A BOM pin (exact version + commit) may select a candidate or
        // deprecated release; unpinned demands only get `released`.
        let chosen = if let Some(commit) = pinned_commit {
            satisfying
                .iter()
                .find(|r| r.commit == commit)
                .ok_or_else(|| {
                    format!(
                        "{cbb}: pinned commit {commit} does not match any registered release satisfying the constraints"
                    )
                })?
        } else {
            satisfying
                .iter()
                .filter(|r| r.status == "released")
                .max_by(|a, b| compare_versions(&a.version, &b.version))
                .ok_or_else(|| {
                    let detail: Vec<String> = cbb_demands
                        .iter()
                        .map(|d| format!("{} (from {})", d.constraint.describe(), d.from))
                        .collect();
                    format!(
                        "{cbb}: no released version satisfies {}; pin one in the BOM to use a candidate release",
                        detail.join(", ")
                    )
                })?
        };

        resolved.insert(
            cbb.to_string(),
            Resolved {
                cbb: cbb.to_string(),
                version: chosen.version.clone(),
                commit: chosen.commit.clone(),
                status: chosen.status.clone(),
                source_repo: entry.source_repo.clone(),
                source_path: entry.source_path.clone(),
                required_by: cbb_demands.iter().map(|d| d.from.clone()).collect(),
            },
        );
    }
    Ok(resolved)
}

fn check_acyclic(
    registry: &BTreeMap<String, CbbEntry>,
    resolved: &BTreeMap<String, Resolved>,
) -> Result<(), String> {
    fn visit(
        id: &str,
        registry: &BTreeMap<String, CbbEntry>,
        resolved: &BTreeMap<String, Resolved>,
        stack: &mut Vec<String>,
        done: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        if done.contains(id) {
            return Ok(());
        }
        if stack.iter().any(|s| s == id) {
            let mut cycle = stack.clone();
            cycle.push(id.to_string());
            return Err(format!("requires cycle: {}", cycle.join(" -> ")));
        }
        stack.push(id.to_string());
        if let Some(entry) = registry.get(id) {
            for req in &entry.requires {
                if resolved.contains_key(&req.cbb) {
                    visit(&req.cbb, registry, resolved, stack, done)?;
                }
            }
        }
        stack.pop();
        done.insert(id.to_string());
        Ok(())
    }
    let mut done = BTreeSet::new();
    for id in resolved.keys() {
        visit(id, registry, resolved, &mut Vec::new(), &mut done)?;
    }
    Ok(())
}

/// Expired overrides are red: fail before solving.
fn check_overrides(
    bom: &Bom,
    registry: &BTreeMap<String, CbbEntry>,
    today: &str,
) -> Result<(), String> {
    for (idx, over) in bom.overrides.iter().enumerate() {
        let label = format!("bom {} overrides[{idx}]", bom.id);
        let obj = over
            .as_object()
            .ok_or_else(|| format!("{label}: expected a mapping"))?;
        let cbb = req_string(obj, "cbb", &label)?;
        if !registry.contains_key(&cbb) {
            return Err(format!("{label}: override for unknown CBB {cbb}"));
        }
        let mut checked = false;
        if let Some(expires) = obj.get("expires") {
            let expires = expires
                .as_str()
                .ok_or_else(|| format!("{label}: expires must be a YYYY-MM-DD date"))?;
            if !is_date(expires) {
                return Err(format!("{label}: expires \"{expires}\" is not a YYYY-MM-DD date"));
            }
            if expires < today {
                return Err(format!(
                    "override for {cbb} expired {expires} (< {today}), remove or renew"
                ));
            }
            checked = true;
        }
        if let Some(expires_bom) = obj.get("expires_bom") {
            let expires_bom = expires_bom
                .as_str()
                .ok_or_else(|| format!("{label}: expires_bom must be a BOM version or date"))?;
            let expired = if is_date(expires_bom) {
                expires_bom < today
            } else {
                compare_versions(&bom.version, expires_bom) == std::cmp::Ordering::Greater
            };
            if expired {
                return Err(format!(
                    "override for {cbb} expired at BOM {expires_bom} (resolving BOM {}), remove or renew",
                    bom.version
                ));
            }
            checked = true;
        }
        if !checked {
            return Err(format!(
                "{label}: override for {cbb} has neither expires nor expires_bom"
            ));
        }
    }
    Ok(())
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && s.bytes()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && (1..=12).contains(&s[5..7].parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&s[8..10].parse::<u32>().unwrap_or(0))
}

fn load_registry(root: &Path) -> Result<BTreeMap<String, CbbEntry>, String> {
    let registry_dir = root.join("registry");
    if !registry_dir.is_dir() {
        return Err(format!(
            "{}: no registry/ directory (is --registry a module-registry checkout?)",
            root.display()
        ));
    }
    let mut files = Vec::new();
    collect_yaml_files(&registry_dir, &mut files)?;
    files.sort();
    let mut entries = BTreeMap::new();
    for file in files {
        let entry = load_cbb_entry(&file)?;
        if entries.insert(entry.id.clone(), entry).is_some() {
            return Err(format!("{}: duplicate CBB id", file.display()));
        }
    }
    if entries.is_empty() {
        return Err(format!("{}: no CBB entries found", registry_dir.display()));
    }
    Ok(entries)
}

fn collect_yaml_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let read = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for item in read {
        let item = item.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = item.path();
        if path.is_dir() {
            collect_yaml_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "yaml" || e == "yml") {
            out.push(path);
        }
    }
    Ok(())
}

fn load_yaml_file(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_yaml(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn req_string(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<String, String> {
    match obj.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        Some(_) => Err(format!(
            "{label}: {key} must be a non-empty string (quote versions/dates in YAML)"
        )),
        None => Err(format!("{label}: missing {key}")),
    }
}

fn load_cbb_entry(path: &Path) -> Result<CbbEntry, String> {
    let label = path.display().to_string();
    let value = load_yaml_file(path)?;
    let obj = value
        .as_object()
        .ok_or_else(|| format!("{label}: expected a YAML mapping"))?;
    let id = req_string(obj, "id", &label)?;
    let source = obj
        .get("source")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{label}: missing source mapping"))?;
    let source_repo = req_string(source, "repo", &label)?;
    let source_path = req_string(source, "path", &label)?;

    let mut requires = Vec::new();
    if let Some(reqs) = obj.get("requires") {
        let reqs = reqs
            .as_array()
            .ok_or_else(|| format!("{label}: requires must be a list"))?;
        for req in reqs {
            requires.push(parse_requires_entry(req, &label, &id)?);
        }
    }

    let releases_raw = obj
        .get("releases")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{label}: missing releases list"))?;
    if releases_raw.is_empty() {
        return Err(format!("{label}: releases must not be empty"));
    }
    let mut releases = Vec::new();
    for (idx, rel) in releases_raw.iter().enumerate() {
        let rel_label = format!("{label} releases[{idx}]");
        let rel = rel
            .as_object()
            .ok_or_else(|| format!("{rel_label}: expected a mapping"))?;
        releases.push(Release {
            version: req_string(rel, "version", &rel_label)?,
            commit: req_string(rel, "commit", &rel_label)?,
            status: req_string(rel, "status", &rel_label)?,
        });
    }

    Ok(CbbEntry {
        id,
        source_repo,
        source_path,
        requires,
        releases,
    })
}

fn parse_requires_entry(req: &Value, label: &str, owner: &str) -> Result<Demand, String> {
    match req {
        Value::String(s) => {
            let mut demand = parse_require(s)
                .map_err(|e| format!("{label}: requires entry \"{s}\": {e}"))?;
            demand.from = owner.to_string();
            Ok(demand)
        }
        Value::Object(map) => {
            let cbb = req_string(map, "cbb", label)?;
            let constraint = match map.get("version").or_else(|| map.get("constraint")) {
                Some(Value::String(s)) => Constraint::parse(s)
                    .map_err(|e| format!("{label}: requires {cbb}: {e}"))?,
                Some(_) => {
                    return Err(format!(
                        "{label}: requires {cbb}: version constraint must be a string"
                    ));
                }
                None => Constraint::any(),
            };
            Ok(Demand {
                cbb,
                constraint,
                commit: None,
                from: owner.to_string(),
            })
        }
        _ => Err(format!(
            "{label}: requires entries must be ids, id@constraint strings, or mappings"
        )),
    }
}

fn load_bom(path: &Path) -> Result<Bom, String> {
    let label = path.display().to_string();
    let value = load_yaml_file(path)?;
    let obj = value
        .as_object()
        .ok_or_else(|| format!("{label}: expected a YAML mapping"))?;
    let id = req_string(obj, "id", &label)?;
    let version = req_string(obj, "version", &label)?;

    let mut components = Vec::new();
    if let Some(comps) = obj.get("components") {
        let comps = comps
            .as_array()
            .ok_or_else(|| format!("{label}: components must be a list"))?;
        for (idx, comp) in comps.iter().enumerate() {
            let comp_label = format!("{label} components[{idx}]");
            let comp = comp
                .as_object()
                .ok_or_else(|| format!("{comp_label}: expected a mapping"))?;
            let cbb = req_string(comp, "cbb", &comp_label)?;
            let comp_version = req_string(comp, "version", &comp_label)?;
            let commit = req_string(comp, "commit", &comp_label)?;
            components.push(Demand {
                cbb,
                constraint: Constraint::exact(&comp_version),
                commit: Some(commit),
                from: format!("bom {id}"),
            });
        }
    }

    let overrides = match obj.get("overrides") {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Null) | None => Vec::new(),
        Some(_) => return Err(format!("{label}: overrides must be a list")),
    };

    Ok(Bom {
        id,
        version,
        components,
        overrides,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn commit(n: u8) -> String {
        format!("{n:02x}").repeat(20)
    }

    /// Write a minimal registry + BOM under a fresh temp dir.
    fn fixture(bom_overrides: &str, extra_registry: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hx-cbb-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("registry/shared")).unwrap();
        fs::create_dir_all(dir.join("registry/linux")).unwrap();
        fs::create_dir_all(dir.join("boms/2026.12")).unwrap();
        fs::write(
            dir.join("registry/shared/cbb-base.yaml"),
            format!(
                "id: cbb-base\nname: base\nkind: shared\ndescription: >-\n  base layer\n  folded text\nlicense: Apache-2.0\nsource:\n  repo: https://github.com/example/base\n  path: foundation\nrequires: []\nreleases:\n  - version: \"2026.11\"\n    commit: {}\n    status: released\n    date: \"2026-11-01\"\n  - version: \"2026.12\"\n    commit: {}\n    status: released\n    date: \"2026-12-01\"\n",
                commit(0x11),
                commit(0x12)
            ),
        )
        .unwrap();
        fs::write(
            dir.join("registry/linux/cbb-app.yaml"),
            format!(
                "id: cbb-app\nname: app\nkind: linux\ndescription: app\nlicense: Apache-2.0\nsource:\n  repo: https://github.com/example/app\n  path: targets/app\nrequires:\n  - cbb-base@>=2026.12\nreleases:\n  - version: \"2026.12\"\n    commit: {}\n    status: released\n    date: \"2026-12-01\"\n",
                commit(0x22)
            ),
        )
        .unwrap();
        for (rel, text) in extra_registry {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::write(
            dir.join("boms/2026.12/bom.yaml"),
            format!(
                "id: bom-2026.12\nversion: \"2026.12\"\nstatus: candidate\ndate: \"2026-12-28\"\npins:\n  - repo: https://github.com/example/app\n    commit: {}\n    role: test\ncomponents:\n  - cbb: cbb-app\n    version: \"2026.12\"\n    commit: {}\noverrides: {bom_overrides}\nverification:\n  - check: test\n    result: pass\n    evidence: test\n    date: \"2026-12-28\"\n",
                commit(0x22),
                commit(0x22)
            ),
        )
        .unwrap();
        dir
    }

    fn resolve_fixture(dir: &Path, requires: &[&str]) -> Result<Value, String> {
        let demands: Vec<Demand> = requires.iter().map(|r| parse_require(r).unwrap()).collect();
        resolve(
            dir,
            &dir.join("boms/2026.12/bom.yaml"),
            &demands,
            "2026-12-29",
        )
    }

    #[test]
    fn resolves_bom_pin_and_transitive_requires() {
        let dir = fixture("[]", &[]);
        let record = resolve_fixture(&dir, &[]).unwrap();
        let resolved = record["resolved"].as_array().unwrap();
        assert_eq!(resolved.len(), 2);
        // Sorted by cbb id: cbb-app pinned by BOM, cbb-base pulled in
        // transitively at the highest released version >= 2026.12.
        assert_eq!(resolved[0]["cbb"], "cbb-app");
        assert_eq!(resolved[0]["version"], "2026.12");
        assert_eq!(resolved[1]["cbb"], "cbb-base");
        assert_eq!(resolved[1]["version"], "2026.12");
        assert_eq!(resolved[1]["commit"], commit(0x12));
        assert_eq!(resolved[1]["required-by"][0], "cbb-app");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn diamond_conflict_is_hard_blocked() {
        // cbb-app requires cbb-base>=2026.12; demanding cbb-base==2026.11
        // at the root makes the diamond unsatisfiable.
        let dir = fixture("[]", &[]);
        let err = resolve_fixture(&dir, &["cbb-base@==2026.11"]).unwrap_err();
        assert!(err.contains("diamond conflict on cbb-base"), "{err}");
        assert!(err.contains("cbb-app"), "{err}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn expired_override_is_red() {
        let dir = fixture(
            "\n  - cbb: cbb-base\n    reason: test\n    expires: \"2020-01-01\"\n    owner: test",
            &[],
        );
        let err = resolve_fixture(&dir, &[]).unwrap_err();
        assert!(err.contains("override for cbb-base expired"), "{err}");
        fs::remove_dir_all(&dir).unwrap();

        // expires_bom older than the BOM being resolved is also red.
        let dir = fixture(
            "\n  - cbb: cbb-base\n    reason: test\n    expires_bom: \"2026.11\"\n    owner: test",
            &[],
        );
        let err = resolve_fixture(&dir, &[]).unwrap_err();
        assert!(err.contains("expired at BOM 2026.11"), "{err}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_compare_is_numeric_per_segment() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("2026.12", "2026.9"), Greater);
        assert_eq!(compare_versions("2026.12", "2026.12.0"), Equal);
        assert_eq!(compare_versions("2026.11", "2026.12"), Less);
        assert!(Constraint::parse(">=2026.11,<2027.01")
            .unwrap()
            .satisfied_by("2026.12"));
        assert!(!Constraint::parse(">=2026.11,<2027.01")
            .unwrap()
            .satisfied_by("2027.01"));
    }
}
