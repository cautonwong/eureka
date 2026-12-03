use std::process::ExitCode;

use crate::cli::west::commands::WestContext;
use crate::cli::west::help;
use crate::cli::west::manifest::{ImportFlag, Manifest, Project};

const DEFAULT_LIST_FORMAT: &str = "{name:12} {path:28} {revision:40} {url}";

pub fn run(ctx: &WestContext, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        if let Some(h) = help::builtin_command_help("list") {
            print!("{h}");
        }
        return ExitCode::SUCCESS;
    }
    let Some(ref topdir) = ctx.topdir else {
        return ctx.no_workspace_error("list");
    };

    let mut all = false;
    let mut inactive = false;
    let mut format = DEFAULT_LIST_FORMAT.to_string();
    let mut manifest_path_from_yaml = false;
    let mut proj_names: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-a" | "--all" => all = true,
            "-i" | "--inactive" => inactive = true,
            "--manifest-path-from-yaml" => manifest_path_from_yaml = true,
            "-f" | "--format" => {
                if i + 1 >= args.len() {
                    eprintln!("west list: error: argument -f/--format: expected one argument");
                    return ExitCode::from(2);
                }
                i += 1;
                format = args[i].clone();
            }
            s if s.starts_with("--format=") => {
                format = s["--format=".len()..].to_string();
            }
            s if s.starts_with("-f") && s.len() > 2 => {
                format = s[2..].to_string();
            }
            other => proj_names.push(other.to_string()),
        }
        i += 1;
    }

    if inactive && !proj_names.is_empty() {
        ctx.log
            .err("-i cannot be combined with an explicit project list", true);
        return ExitCode::from(1);
    }

    let manifest = match Manifest::from_topdir(topdir, &ctx.config, ImportFlag::Default) {
        Ok(m) => m,
        Err(_) => {
            ctx.log.err(
                "can't run west list; it requires the manifest, which was not available. Try \"west -vv manifest --validate\" to debug.",
                true,
            );
            return ExitCode::from(1);
        }
    };

    let projects = match manifest.get_projects(&proj_names, true, false) {
        Ok(ps) => ps,
        Err(e) => {
            ctx.log.err(&e, true);
            return ExitCode::from(1);
        }
    };

    for p in projects {
        let include = manifest.is_active(p) != inactive;
        if !(all || !proj_names.is_empty() || include) {
            continue;
        }
        match render_format(&format, p, &manifest, manifest_path_from_yaml) {
            Ok(line) => ctx.log.inf(&line, false),
            Err(e) => {
                ctx.log.err(&e, true);
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::SUCCESS
}

fn field_value(
    key: &str,
    p: &Project,
    manifest: &Manifest,
    manifest_path_from_yaml: bool,
) -> Result<String, String> {
    Ok(match key {
        "name" => p.name.clone(),
        "path" => {
            if p.is_manifest_project && manifest_path_from_yaml {
                manifest
                    .self_path_from_yaml
                    .clone()
                    .unwrap_or_else(|| "None".to_string())
            } else {
                p.path.clone()
            }
        }
        "abspath" => p
            .abspath
            .as_ref()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| "None".to_string()),
        "posixpath" => p.posixpath().unwrap_or_else(|| "None".to_string()),
        "revision" => p.revision.clone(),
        "url" => p.url.clone().unwrap_or_else(|| "N/A".to_string()),
        "cloned" => if p.is_cloned() {
            "cloned"
        } else {
            "not cloned"
        }
        .to_string(),
        "clone_depth" => p
            .clone_depth
            .map(|d| d.to_string())
            .unwrap_or_else(|| "None".to_string()),
        "groups" => p.groups.join(","),
        "description" => p.description.clone().unwrap_or_default(),
        "sha" => p.sha("HEAD").map_err(|_| {
            format!(
                "cannot get sha for uncloned project {}; run \"west update {}\" and retry",
                p.name, p.name
            )
        })?,
        "manifest_path" => manifest
            .path
            .as_ref()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| "None".to_string()),
        "manifest_file" => manifest
            .path
            .as_ref()
            .and_then(|x| x.file_name())
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_else(|| "None".to_string()),
        other => return Err(format!("unknown format key \"{other}\"")),
    })
}

fn format_with_spec(val: &str, spec: &str) -> String {
    if spec.is_empty() {
        return val.to_string();
    }
    let (align, width_str) = if let Some(rest) = spec.strip_prefix('<') {
        ('<', rest)
    } else if let Some(rest) = spec.strip_prefix('>') {
        ('>', rest)
    } else if let Some(rest) = spec.strip_prefix('^') {
        ('^', rest)
    } else {
        ('<', spec)
    };
    let Ok(width) = width_str.parse::<usize>() else {
        return val.to_string();
    };
    let len = val.chars().count();
    if len >= width {
        return val.to_string();
    }
    let pad = width - len;
    match align {
        '>' => format!("{}{val}", " ".repeat(pad)),
        '^' => {
            let left = pad / 2;
            format!("{}{val}{}", " ".repeat(left), " ".repeat(pad - left))
        }
        _ => format!("{val}{}", " ".repeat(pad)),
    }
}

pub(crate) fn render_format(
    fmt: &str,
    p: &Project,
    manifest: &Manifest,
    manifest_path_from_yaml: bool,
) -> Result<String, String> {
    let mut out = String::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                out.push('{');
                i += 2;
                continue;
            }
            let Some(end) = chars[i + 1..].iter().position(|&c| c == '}') else {
                return Err(format!("unclosed '{{' in format string \"{fmt}\""));
            };
            let token: String = chars[i + 1..i + 1 + end].iter().collect();
            let (key, spec) = token.split_once(':').unwrap_or((&token, ""));
            let val = field_value(key, p, manifest, manifest_path_from_yaml)?;
            out.push_str(&format_with_spec(&val, spec));
            i = i + 2 + end;
        } else if chars[i] == '}' && i + 1 < chars.len() && chars[i + 1] == '}' {
            out.push('}');
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    Ok(out)
}
