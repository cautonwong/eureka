//! The Rust port of `src/west/manifest.py`.

#![forbid(unsafe_code)]

use serde_json::{Map, Number, Value};

const VALID_SCHEMA_VERS: &[&str] = &[
    "0.6.99", "0.7", "0.8", "0.9", "0.10", "0.12", "0.13", "1.0", "1.2",
];
const MAX_SCHEMA_VER: (u64, u64) = (1, 2);

fn malformed(msg: impl Into<String>) -> String {
    format!("west.manifest.MalformedManifest: {}", msg.into())
}

fn parser_err(msg: impl Into<String>) -> String {
    format!("yaml.parser.ParserError: {}", msg.into())
}

fn is_non_dict_marker(map: &Map<String, Value>) -> bool {
    if map.len() != 1 {
        return false;
    }
    matches!(
        map.keys().next().map(String::as_str),
        Some(
            "$tuple"
                | "$set"
                | "$bytes"
                | "$path"
                | "$int"
                | "$float"
                | "$num"
                | "$utf16"
                | "$object"
                | "$cycle"
        )
    )
}

fn py_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(m) => {
            if m.len() == 1 {
                match m.keys().next().map(String::as_str) {
                    Some("$tuple") => return "tuple",
                    Some("$set") => return "set",
                    Some("$bytes") => return "bytes",
                    Some("$path") => return "Path",
                    Some("$int") => return "int",
                    Some("$float" | "$num") => return "float",
                    Some("$utf16") => return "str",
                    _ => {}
                }
            }
            "dict"
        }
    }
}

fn format_py_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".to_string();
    }
    if f.is_infinite() {
        return if f.is_sign_negative() { "-inf" } else { "inf" }.to_string();
    }
    let s = f.to_string();
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        format!("{s}.0")
    } else {
        s
    }
}

fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                format_py_float(f)
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        Value::Object(m) if m.len() == 1 => {
            if let Some(s) = m.get("$float").and_then(Value::as_str) {
                s.to_string()
            } else if let Some(s) = m.get("$int").and_then(Value::as_str) {
                s.to_string()
            } else {
                v.to_string()
            }
        }
        _ => v.to_string(),
    }
}

fn version_gt_max(raw: &str) -> Result<bool, String> {
    let s = raw.trim();
    let s = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s);
    let (epoch, rest) = match s.split_once('!') {
        Some((ep, r)) => {
            let e = ep.parse::<u64>().map_err(|_| {
                format!("packaging.version.InvalidVersion: Invalid version: '{raw}'")
            })?;
            (e, r)
        }
        None => (0, s),
    };
    let main = rest.split('+').next().unwrap_or(rest);
    let end = main
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(main.len());
    let release_str = main[..end].trim_end_matches('.');
    if release_str.is_empty() {
        return Err(format!(
            "packaging.version.InvalidVersion: Invalid version: '{raw}'"
        ));
    }
    let mut parts = Vec::new();
    for seg in release_str.split('.') {
        let n = seg
            .parse::<u64>()
            .map_err(|_| format!("packaging.version.InvalidVersion: Invalid version: '{raw}'"))?;
        parts.push(n);
    }
    let suffix = &main[end..];
    let major = *parts.first().unwrap_or(&0);
    let minor = *parts.get(1).unwrap_or(&0);
    let extra_nonzero = parts.iter().skip(2).any(|&x| x > 0);
    if epoch > 0 {
        return Ok(true);
    }
    if (major, minor) != MAX_SCHEMA_VER {
        return Ok((major, minor) > MAX_SCHEMA_VER);
    }
    if extra_nonzero {
        return Ok(true);
    }
    // Same major.minor (1.2): only `.postN` is greater than final 1.2.
    Ok(suffix.to_ascii_lowercase().contains("post"))
}

fn is_str_val(v: &Value) -> bool {
    match v {
        Value::String(_) => true,
        Value::Object(m) if m.len() == 1 => m.contains_key("$bytes") || m.contains_key("$utf16"),
        _ => false,
    }
}

fn is_int_val(v: &Value) -> bool {
    match v {
        Value::Number(n) => !n.is_f64() && (n.is_i64() || n.is_u64()),
        Value::Object(m) if m.len() == 1 => m.contains_key("$int"),
        _ => false,
    }
}

fn is_float_val(v: &Value) -> bool {
    match v {
        Value::Number(_) => true,
        Value::String(s) => s.trim().parse::<f64>().is_ok(),
        Value::Object(m) if m.len() == 1 => {
            m.contains_key("$float") || m.contains_key("$int") || m.contains_key("$num")
        }
        _ => false,
    }
}

fn is_text_val(v: &Value) -> bool {
    is_str_val(v) || is_int_val(v) || is_float_val(v)
}

fn check_opt_str(v: &Value, path: &str) -> Result<(), String> {
    if v.is_null() || is_str_val(v) {
        Ok(())
    } else {
        Err(malformed(format!(
            "Schema validation failed:\n - Value '{v}' is not of type 'str'. Path: '{path}'."
        )))
    }
}

fn check_groups(v: &Value, path: &str) -> Result<(), String> {
    if v.is_null() {
        return Ok(());
    }
    let Some(arr) = v.as_array() else {
        return Err(malformed(format!(
            "Schema validation failed:\n - Value '{v}' is not a list. Path: '{path}'."
        )));
    };
    for (i, item) in arr.iter().enumerate() {
        if !(is_str_val(item) || is_int_val(item) || is_float_val(item)) {
            return Err(malformed(format!(
                "Schema validation failed:\n - Value '{item}' is not of type 'str|int|float'. Path: '{path}/{i}'."
            )));
        }
    }
    Ok(())
}

fn validate_map_keys(
    m: &Map<String, Value>,
    allowed: &[&str],
    required: &[&str],
    path: &str,
) -> Result<(), String> {
    for &req in required {
        match m.get(req) {
            Some(v) if !v.is_null() => {}
            _ => {
                return Err(malformed(format!(
                    "Schema validation failed:\n - Cannot find required key '{req}'. Path: '{path}'."
                )));
            }
        }
    }
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(malformed(format!(
                "Schema validation failed:\n - Key '{k}' was not defined. Path: '{path}'."
            )));
        }
    }
    Ok(())
}

fn validate_schema(manifest: &Map<String, Value>) -> Result<(), String> {
    validate_map_keys(
        manifest,
        &[
            "version",
            "defaults",
            "remotes",
            "projects",
            "group-filter",
            "self",
        ],
        &[],
        "",
    )?;

    if let Some(v) = manifest.get("version")
        && !v.is_null()
        && !is_text_val(v)
    {
        return Err(malformed(format!(
            "Schema validation failed:\n - Value '{v}' is not of type 'text'. Path: '/version'."
        )));
    }

    if let Some(v) = manifest.get("defaults")
        && !v.is_null()
    {
        let Some(m) = v.as_object() else {
            return Err(malformed(
                "Schema validation failed:\n - Value for 'defaults' is not a map. Path: '/defaults'.",
            ));
        };
        validate_map_keys(m, &["remote", "revision"], &[], "/defaults")?;
        if let Some(r) = m.get("remote") {
            check_opt_str(r, "/defaults/remote")?;
        }
        if let Some(r) = m.get("revision") {
            check_opt_str(r, "/defaults/revision")?;
        }
    }

    if let Some(v) = manifest.get("remotes")
        && !v.is_null()
    {
        let Some(arr) = v.as_array() else {
            return Err(malformed(
                "Schema validation failed:\n - Value for 'remotes' is not a list. Path: '/remotes'.",
            ));
        };
        for (i, item) in arr.iter().enumerate() {
            let p = format!("/remotes/{i}");
            let Some(m) = item.as_object() else {
                return Err(malformed(format!(
                    "Schema validation failed:\n - Value '{item}' is not a map. Path: '{p}'."
                )));
            };
            validate_map_keys(m, &["name", "url-base"], &["name", "url-base"], &p)?;
            if let Some(x) = m.get("name") {
                check_opt_str(x, &format!("{p}/name"))?;
            }
            if let Some(x) = m.get("url-base") {
                check_opt_str(x, &format!("{p}/url-base"))?;
            }
        }
    }

    if let Some(v) = manifest.get("projects")
        && !v.is_null()
    {
        let Some(arr) = v.as_array() else {
            return Err(malformed(
                "Schema validation failed:\n - Value for 'projects' is not a list. Path: '/projects'.",
            ));
        };
        const PROJ_KEYS: &[&str] = &[
            "name",
            "description",
            "remote",
            "repo-path",
            "url",
            "revision",
            "path",
            "submodules",
            "clone-depth",
            "west-commands",
            "import",
            "groups",
            "userdata",
        ];
        const STR_KEYS: &[&str] = &[
            "name",
            "description",
            "remote",
            "repo-path",
            "url",
            "path",
            "west-commands",
        ];
        for (i, item) in arr.iter().enumerate() {
            let p = format!("/projects/{i}");
            let Some(m) = item.as_object() else {
                return Err(malformed(format!(
                    "Schema validation failed:\n - Value '{item}' is not a map. Path: '{p}'."
                )));
            };
            validate_map_keys(m, PROJ_KEYS, &["name"], &p)?;
            for &k in STR_KEYS {
                if let Some(x) = m.get(k) {
                    check_opt_str(x, &format!("{p}/{k}"))?;
                }
            }
            if let Some(x) = m.get("revision")
                && !x.is_null()
                && !is_text_val(x)
            {
                return Err(malformed(format!(
                    "Schema validation failed:\n - Value '{x}' is not of type 'text'. Path: '{p}/revision'."
                )));
            }
            if let Some(x) = m.get("clone-depth")
                && !x.is_null()
                && !is_int_val(x)
            {
                return Err(malformed(format!(
                    "Schema validation failed:\n - Value '{x}' is not of type 'int'. Path: '{p}/clone-depth'."
                )));
            }
            if let Some(x) = m.get("groups") {
                check_groups(x, &format!("{p}/groups"))?;
            }
        }
    }

    if let Some(v) = manifest.get("group-filter") {
        check_groups(v, "/group-filter")?;
    }

    if let Some(v) = manifest.get("self")
        && !v.is_null()
    {
        let Some(m) = v.as_object() else {
            return Err(malformed(
                "Schema validation failed:\n - Value for 'self' is not a map. Path: '/self'.",
            ));
        };
        validate_map_keys(
            m,
            &["path", "west-commands", "import", "userdata"],
            &[],
            "/self",
        )?;
        if let Some(x) = m.get("path") {
            check_opt_str(x, "/self/path")?;
        }
        if let Some(x) = m.get("west-commands") {
            check_opt_str(x, "/self/west-commands")?;
        }
    }

    Ok(())
}

// ---- Lightweight YAML 1.1 SafeLoader parser ----

struct YamlLine<'a> {
    indent: usize,
    text: &'a str,
}

fn strip_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
        } else if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else {
            match b {
                b'\'' => in_single = true,
                b'"' => in_double = true,
                b'#' if i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t' => {
                    return s[..i].trim_end();
                }
                _ => {}
            }
        }
        i += 1;
    }
    s.trim_end()
}

fn find_mapping_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
        } else if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else {
            match b {
                b'\'' => in_single = true,
                b'"' => in_double = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                b':' if depth == 0
                    && (i + 1 == bytes.len() || bytes[i + 1] == b' ' || bytes[i + 1] == b'\t') =>
                {
                    return Some(i);
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn unquote_double(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('/') => out.push('/'),
                Some('0') => out.push('\0'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => return Err(malformed("unterminated escape in double-quoted string")),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

fn parse_scalar(raw: &str) -> Result<Value, String> {
    let s = raw.trim();
    if s.is_empty() || matches!(s, "null" | "Null" | "NULL" | "~") {
        return Ok(Value::Null);
    }
    if let Some(inner) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"'))
        && s.len() >= 2
    {
        return Ok(Value::String(unquote_double(inner)?));
    }
    if let Some(inner) = s.strip_prefix('\'').and_then(|x| x.strip_suffix('\''))
        && s.len() >= 2
    {
        return Ok(Value::String(inner.replace("''", "'")));
    }
    match s {
        "true" | "True" | "TRUE" | "yes" | "Yes" | "YES" | "on" | "On" | "ON" | "y" | "Y" => {
            return Ok(Value::Bool(true));
        }
        "false" | "False" | "FALSE" | "no" | "No" | "NO" | "off" | "Off" | "OFF" | "n" | "N" => {
            return Ok(Value::Bool(false));
        }
        _ => {}
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))
        && let Ok(v) = i64::from_str_radix(hex, 16)
    {
        return Ok(Value::Number(Number::from(v)));
    }
    if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O"))
        && let Ok(v) = i64::from_str_radix(oct, 8)
    {
        return Ok(Value::Number(Number::from(v)));
    }
    if let Ok(v) = s.parse::<i64>() {
        return Ok(Value::Number(Number::from(v)));
    }
    if (s.contains('.') || s.contains('e') || s.contains('E'))
        && let Ok(f) = s.parse::<f64>()
        && f.is_finite()
        && let Some(num) = Number::from_f64(f)
    {
        return Ok(Value::Number(num));
    }
    Ok(Value::String(s.to_string()))
}

fn split_flow_items(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
        } else if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
        } else {
            match b {
                b'\'' => in_single = true,
                b'"' => in_double = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    parts.push(s[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn parse_inline(raw: &str) -> Result<Value, String> {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('[') {
        let Some(inner) = rest.strip_suffix(']') else {
            return Err(parser_err(
                "while parsing a flow sequence, did not find expected ',' or ']'",
            ));
        };
        let mut out = Vec::new();
        for item in split_flow_items(inner) {
            out.push(parse_inline(item)?);
        }
        return Ok(Value::Array(out));
    }
    if let Some(rest) = s.strip_prefix('{') {
        let Some(inner) = rest.strip_suffix('}') else {
            return Err(parser_err(
                "while parsing a flow mapping, did not find expected ',' or '}'",
            ));
        };
        let mut map = Map::new();
        for item in split_flow_items(inner) {
            let Some(colon) = find_mapping_colon(item) else {
                return Err(parser_err("expected ':' in flow mapping"));
            };
            let k = parse_scalar(item[..colon].trim())?;
            let key = py_str(&k);
            let val = parse_inline(item[colon + 1..].trim())?;
            map.insert(key, val);
        }
        return Ok(Value::Object(map));
    }
    parse_scalar(s)
}

fn parse_block(
    lines: &[YamlLine<'_>],
    idx: &mut usize,
    min_indent: usize,
) -> Result<Value, String> {
    if *idx >= lines.len() || lines[*idx].indent < min_indent {
        return Ok(Value::Null);
    }
    let base_indent = lines[*idx].indent;
    let first = lines[*idx].text;
    if first == "-" || first.starts_with("- ") {
        parse_block_seq(lines, idx, base_indent)
    } else if find_mapping_colon(first).is_some() {
        parse_block_map(lines, idx, base_indent)
    } else {
        *idx += 1;
        parse_inline(first)
    }
}

fn parse_block_seq(
    lines: &[YamlLine<'_>],
    idx: &mut usize,
    indent: usize,
) -> Result<Value, String> {
    let mut out = Vec::new();
    while *idx < lines.len() && lines[*idx].indent == indent {
        let text = lines[*idx].text;
        let rest = if text == "-" {
            ""
        } else if let Some(r) = text.strip_prefix("- ") {
            r.trim_start()
        } else {
            break;
        };
        let item_col = indent + 2;
        *idx += 1;
        if rest.is_empty() {
            out.push(parse_block(lines, idx, indent + 1)?);
        } else if let Some(colon) = find_mapping_colon(rest) {
            let mut map = Map::new();
            insert_map_entry(&mut map, rest, colon, lines, idx, item_col)?;
            while *idx < lines.len() && lines[*idx].indent == item_col {
                let t = lines[*idx].text;
                let Some(c) = find_mapping_colon(t) else {
                    break;
                };
                *idx += 1;
                insert_map_entry(&mut map, t, c, lines, idx, item_col)?;
            }
            out.push(Value::Object(map));
        } else {
            out.push(parse_inline(rest)?);
        }
    }
    Ok(Value::Array(out))
}

fn insert_map_entry(
    map: &mut Map<String, Value>,
    text: &str,
    colon: usize,
    lines: &[YamlLine<'_>],
    idx: &mut usize,
    key_indent: usize,
) -> Result<(), String> {
    let key = py_str(&parse_scalar(text[..colon].trim())?);
    let val_str = text[colon + 1..].trim();
    let val = if val_str.is_empty() {
        if *idx < lines.len() {
            let next_indent = lines[*idx].indent;
            let next_is_seq = lines[*idx].text == "-" || lines[*idx].text.starts_with("- ");
            if next_indent > key_indent || (next_indent == key_indent && next_is_seq) {
                parse_block(lines, idx, next_indent)?
            } else {
                Value::Null
            }
        } else {
            Value::Null
        }
    } else {
        parse_inline(val_str)?
    };
    map.insert(key, val);
    Ok(())
}

fn parse_block_map(
    lines: &[YamlLine<'_>],
    idx: &mut usize,
    indent: usize,
) -> Result<Value, String> {
    let mut map = Map::new();
    while *idx < lines.len() && lines[*idx].indent == indent {
        let text = lines[*idx].text;
        let Some(colon) = find_mapping_colon(text) else {
            break;
        };
        *idx += 1;
        insert_map_entry(&mut map, text, colon, lines, idx, indent)?;
    }
    Ok(Value::Object(map))
}

fn parse_yaml(input: &str) -> Result<Value, String> {
    let mut lines = Vec::new();
    for raw in input.lines() {
        let stripped = strip_comment(raw);
        if stripped.trim().is_empty() {
            continue;
        }
        let indent = stripped.bytes().take_while(|&b| b == b' ').count();
        let text = &stripped[indent..];
        if text == "---" || text == "..." {
            continue;
        }
        if text.starts_with('\t') {
            return Err(malformed(input));
        }
        lines.push(YamlLine { indent, text });
    }
    if lines.is_empty() {
        return Ok(Value::Null);
    }
    let mut idx = 0;
    parse_block(&lines, &mut idx, 0)
}

fn validate_dict_in_place(as_dict: &mut Map<String, Value>) -> Result<(), String> {
    if !as_dict.contains_key("manifest") {
        return Err(malformed("manifest data contains no \"manifest\" key"));
    }
    if as_dict.get("manifest").is_some_and(Value::is_null) {
        as_dict.insert("manifest".to_string(), Value::Object(Map::new()));
    }
    let Some(manifest) = as_dict.get_mut("manifest").and_then(Value::as_object_mut) else {
        return Err(malformed("manifest value is not a dictionary"));
    };

    if let Some(ver_val) = manifest.get("version") {
        let (ver_str, casted) = match ver_val {
            Value::String(s) => (s.clone(), false),
            other => (py_str(other), true),
        };
        if version_gt_max(&ver_str)? {
            return Err(format!("west.manifest.ManifestVersionError: {ver_str}"));
        }
        if !VALID_SCHEMA_VERS.contains(&ver_str.as_str()) {
            let mut msg = format!(
                "invalid version {ver_str}; must be one of: {}",
                VALID_SCHEMA_VERS.join(", ")
            );
            if casted {
                msg.push_str(". Do you need to quote the value (e.g. \"0.10\" instead of 0.10)?");
            }
            return Err(malformed(msg));
        }
    }

    validate_schema(manifest)?;

    if manifest.get("projects").is_none_or(Value::is_null) {
        manifest.insert("projects".to_string(), Value::Array(Vec::new()));
    }
    Ok(())
}

/// Port of `validate` (`src/west/manifest.py:576`).
///
/// The original changes `data` in place: this port takes it by `&mut` and must leave it as the original does.
pub fn validate(data: &mut Value) -> Result<Value, String> {
    match data {
        Value::String(s) => {
            let mut parsed = parse_yaml(s)?;
            let Some(map) = parsed.as_object_mut() else {
                return Err(malformed(format!("{s} is not a YAML dictionary")));
            };
            validate_dict_in_place(map)?;
            Ok(parsed)
        }
        Value::Object(map) if !is_non_dict_marker(map) => {
            validate_dict_in_place(map)?;
            Ok(Value::Object(map.clone()))
        }
        other => Err(format!(
            "TypeError: {other} has type <class '{}'>, expected raw str data or a loaded YAML dict",
            py_type_name(other)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_empty_manifest_string() {
        let mut v = json!("manifest:\n");
        let out = validate(&mut v).expect("valid");
        assert_eq!(out, json!({"manifest": {"projects": []}}));
        assert_eq!(v, json!("manifest:\n"));
    }

    #[test]
    fn mutates_dict_in_place() {
        let mut v = json!({"manifest": null});
        let out = validate(&mut v).expect("valid");
        assert_eq!(out, json!({"manifest": {"projects": []}}));
        assert_eq!(v, json!({"manifest": {"projects": []}}));
    }

    #[test]
    fn rejects_invalid_types_and_versions() {
        let mut num = json!(123);
        assert!(validate(&mut num).unwrap_err().starts_with("TypeError:"));

        let mut future = json!("manifest:\n  version: \"99.0\"\n");
        assert!(
            validate(&mut future)
                .unwrap_err()
                .starts_with("west.manifest.ManifestVersionError:")
        );

        let mut unquoted = json!("manifest:\n  version: 0.10\n");
        assert!(
            validate(&mut unquoted)
                .unwrap_err()
                .starts_with("west.manifest.MalformedManifest:")
        );
    }

    #[test]
    fn rejects_unclosed_flow_and_unknown_key() {
        let mut bad_flow = json!("manifest: [unclosed");
        assert!(
            validate(&mut bad_flow)
                .unwrap_err()
                .starts_with("yaml.parser.ParserError:")
        );

        let mut unknown = json!("manifest:\n  unknown_key: 1\n");
        assert!(
            validate(&mut unknown)
                .unwrap_err()
                .starts_with("west.manifest.MalformedManifest:")
        );
    }
}
