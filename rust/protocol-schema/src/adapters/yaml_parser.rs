use serde_json::{Map, Number, Value};

/// Deterministic YAML 1.2 subset parser producing `serde_json::Value` (with `preserve_order`).
/// Supports block maps/sequences, inline flow `[...]` / `{...}`, block scalars
/// (`>`/`|` with `-`/`+` chomping), hex `0x...` integers, booleans, nulls,
/// single/double-quoted strings, and `#` comments.
pub fn parse_yaml(input: &str) -> Result<Value, String> {
    let lines = preprocess_lines(input);
    if lines.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let mut pos = 0usize;
    let base_indent = lines[0].indent;
    parse_node(&lines, &mut pos, base_indent)
}

#[derive(Debug, Clone)]
struct Line {
    line_no: usize,
    indent: usize,
    text: String,
}

fn preprocess_lines(input: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut flow_depth: i32 = 0;
    let raw_lines: Vec<&str> = input.lines().collect();
    let mut idx = 0usize;

    while idx < raw_lines.len() {
        let raw = raw_lines[idx];
        let no_cr = raw.strip_suffix('\r').unwrap_or(raw);
        let stripped = strip_comment(no_cr);
        let trimmed = stripped.trim();
        idx += 1;
        if trimmed.is_empty() || (flow_depth == 0 && (trimmed == "---" || trimmed == "...")) {
            continue;
        }
        let delta = flow_bracket_delta(trimmed);
        if flow_depth > 0
            && let Some(prev) = out.last_mut()
        {
            prev.text.push(' ');
            prev.text.push_str(trimmed);
            flow_depth = (flow_depth + delta).max(0);
            continue;
        }
        let indent = no_cr.bytes().take_while(|&b| b == b' ').count();
        // Block scalar (`key: >-`, `- |`, ...): consume the indented
        // content lines raw (no comment stripping) and rewrite the
        // header line as `key: "<content>"`.
        if let Some((prefix, folded, chomping)) = block_scalar_header(trimmed) {
            let (content, consumed) = collect_block_scalar(&raw_lines, idx, indent, folded, chomping);
            idx += consumed;
            let quoted = serde_json::to_string(&content).unwrap_or_else(|_| "\"\"".to_string());
            out.push(Line {
                line_no: idx - consumed,
                indent,
                text: format!("{prefix}{quoted}"),
            });
            continue;
        }
        out.push(Line {
            line_no: idx,
            indent,
            text: trimmed.to_string(),
        });
        flow_depth = (flow_depth + delta).max(0);
    }
    out
}

/// If `trimmed` ends in a block-scalar indicator in value position,
/// return (text prefix before the indicator, folded?, chomping char).
fn block_scalar_header(trimmed: &str) -> Option<(String, bool, Option<char>)> {
    let (prefix, indicator) = if let Some(rest) = trimmed.strip_prefix("- ") {
        match split_kv(rest) {
            Some((k, v)) => (format!("- {k}: "), v),
            None => ("- ".to_string(), rest.trim()),
        }
    } else if let Some((k, v)) = split_kv(trimmed) {
        (format!("{k}: "), v)
    } else {
        (String::new(), trimmed)
    };
    let mut chars = indicator.chars();
    let folded = match chars.next() {
        Some('>') => true,
        Some('|') => false,
        _ => return None,
    };
    let chomping = match chars.next() {
        None => None,
        Some(c @ ('-' | '+')) => Some(c),
        _ => return None,
    };
    if chars.next().is_some() {
        return None;
    }
    Some((prefix, folded, chomping))
}

/// Collect block-scalar content starting at `start` (lines after the
/// header at `header_indent`). Returns (content, lines consumed).
fn collect_block_scalar(
    raw_lines: &[&str],
    start: usize,
    header_indent: usize,
    folded: bool,
    chomping: Option<char>,
) -> (String, usize) {
    let mut content_indent: Option<usize> = None;
    let mut lines: Vec<String> = Vec::new();
    let mut i = start;
    while i < raw_lines.len() {
        let raw = raw_lines[i].strip_suffix('\r').unwrap_or(raw_lines[i]);
        if raw.trim().is_empty() {
            // Blank lines belong to the scalar only if more content follows.
            let mut j = i;
            while j < raw_lines.len() && raw_lines[j].trim().is_empty() {
                j += 1;
            }
            let next_indent = raw_lines
                .get(j)
                .map(|l| l.bytes().take_while(|&b| b == b' ').count());
            match (content_indent, next_indent) {
                (Some(ci), Some(ni)) if ni >= ci => {
                    for _ in i..j {
                        lines.push(String::new());
                    }
                    i = j;
                    continue;
                }
                _ => break,
            }
        }
        let indent = raw.bytes().take_while(|&b| b == b' ').count();
        let ci = match content_indent {
            Some(ci) => ci,
            None => {
                if indent <= header_indent {
                    break;
                }
                content_indent = Some(indent);
                indent
            }
        };
        if indent < ci {
            break;
        }
        lines.push(raw[ci..].to_string());
        i += 1;
    }

    let mut content = if folded {
        let mut out = String::new();
        for line in &lines {
            if line.is_empty() {
                out.push('\n');
            } else {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push_str(line);
            }
        }
        out
    } else {
        lines.join("\n")
    };
    match chomping {
        Some('-') => {}
        Some('+') => content.push('\n'),
        _ => {
            if !content.is_empty() {
                content.push('\n');
            }
        }
    }
    (content, i - start)
}

fn flow_bracket_delta(s: &str) -> i32 {
    let mut delta = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for b in s.bytes() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' if in_double => escaped = true,
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'[' | b'{' if !in_single && !in_double => delta += 1,
            b']' | b'}' if !in_single && !in_double => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn strip_comment(s: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' if in_double => escaped = true,
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double && (i == 0 || bytes[i - 1].is_ascii_whitespace()) => {
                return &s[..i];
            }
            _ => {}
        }
    }
    s
}

fn parse_node(lines: &[Line], pos: &mut usize, min_indent: usize) -> Result<Value, String> {
    if *pos >= lines.len() {
        return Ok(Value::Null);
    }
    let cur = &lines[*pos];
    if cur.text == "-" || cur.text.starts_with("- ") {
        parse_sequence(lines, pos, cur.indent)
    } else if split_kv(&cur.text).is_some() {
        parse_mapping(lines, pos, cur.indent.max(min_indent))
    } else {
        let val = parse_scalar_or_flow(&cur.text, cur.line_no)?;
        *pos += 1;
        Ok(val)
    }
}

fn parse_sequence(lines: &[Line], pos: &mut usize, seq_indent: usize) -> Result<Value, String> {
    let mut arr = Vec::new();
    while *pos < lines.len() {
        let cur = &lines[*pos];
        if cur.indent < seq_indent {
            break;
        }
        if cur.indent > seq_indent {
            return Err(format!(
                "line {}: unexpected indentation in sequence",
                cur.line_no
            ));
        }
        if !(cur.text == "-" || cur.text.starts_with("- ")) {
            break;
        }
        let line_no = cur.line_no;
        let rest = cur.text.strip_prefix('-').unwrap_or("").trim();
        *pos += 1;

        if rest.is_empty() {
            if *pos < lines.len() && lines[*pos].indent > seq_indent {
                let child_indent = lines[*pos].indent;
                arr.push(parse_node(lines, pos, child_indent)?);
            } else {
                arr.push(Value::Null);
            }
        } else if let Some((k, v)) = split_kv(rest) {
            // Inline mapping starting on the `- ` line (e.g. `- key: 0x00100200`)
            let mut map = Map::new();
            let item_indent = seq_indent + 2;
            let val = if v.is_empty() {
                if *pos < lines.len() && lines[*pos].indent > item_indent {
                    let child_indent = lines[*pos].indent;
                    parse_node(lines, pos, child_indent)?
                } else if *pos < lines.len()
                    && lines[*pos].indent == item_indent
                    && (lines[*pos].text == "-" || lines[*pos].text.starts_with("- "))
                {
                    parse_sequence(lines, pos, item_indent)?
                } else {
                    Value::Null
                }
            } else {
                parse_scalar_or_flow(v, line_no)?
            };
            map.insert(unquote_key(k)?, val);

            // Continue reading sibling keys of this mapping item at indent > seq_indent
            if *pos < lines.len() && lines[*pos].indent > seq_indent {
                let map_indent = lines[*pos].indent;
                parse_mapping_into(lines, pos, map_indent, &mut map)?;
            }
            arr.push(Value::Object(map));
        } else {
            arr.push(parse_scalar_or_flow(rest, line_no)?);
        }
    }
    Ok(Value::Array(arr))
}

fn parse_mapping(lines: &[Line], pos: &mut usize, map_indent: usize) -> Result<Value, String> {
    let mut map = Map::new();
    parse_mapping_into(lines, pos, map_indent, &mut map)?;
    Ok(Value::Object(map))
}

fn parse_mapping_into(
    lines: &[Line],
    pos: &mut usize,
    map_indent: usize,
    map: &mut Map<String, Value>,
) -> Result<(), String> {
    while *pos < lines.len() {
        let cur = &lines[*pos];
        if cur.indent < map_indent {
            break;
        }
        if cur.indent > map_indent {
            return Err(format!(
                "line {}: unexpected indentation in mapping",
                cur.line_no
            ));
        }
        if cur.text == "-" || cur.text.starts_with("- ") {
            break;
        }
        let line_no = cur.line_no;
        let Some((k, v)) = split_kv(&cur.text) else {
            return Err(format!(
                "line {}: expected `key: value` in mapping, got `{}`",
                line_no, cur.text
            ));
        };
        let key = unquote_key(k)?;
        let val_str = v.to_string();
        *pos += 1;

        let val = if val_str.is_empty() {
            if *pos < lines.len() && lines[*pos].indent > map_indent {
                let child_indent = lines[*pos].indent;
                parse_node(lines, pos, child_indent)?
            } else if *pos < lines.len()
                && lines[*pos].indent == map_indent
                && (lines[*pos].text == "-" || lines[*pos].text.starts_with("- "))
            {
                parse_sequence(lines, pos, map_indent)?
            } else {
                Value::Null
            }
        } else {
            parse_scalar_or_flow(&val_str, line_no)?
        };
        map.insert(key, val);
    }
    Ok(())
}

/// Split `key: value` at the first `:` outside quotes/brackets that is followed by EOL or whitespace.
fn split_kv(s: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut depth = 0i32;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' if in_double => escaped = true,
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'[' | b'{' if !in_single && !in_double => depth += 1,
            b']' | b'}' if !in_single && !in_double => depth -= 1,
            b':' if !in_single
                && !in_double
                && depth == 0
                && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace()) =>
            {
                return Some((s[..i].trim(), s[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

fn unquote_key(k: &str) -> Result<String, String> {
    let t = k.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        Ok(t[1..t.len() - 1].to_string())
    } else if t.is_empty() {
        Err("empty mapping key".to_string())
    } else {
        Ok(t.to_string())
    }
}

fn parse_scalar_or_flow(s: &str, line_no: usize) -> Result<Value, String> {
    let t = s.trim();
    if t.starts_with('[') {
        return parse_flow_seq(t, line_no);
    }
    if t.starts_with('{') {
        return parse_flow_map(t, line_no);
    }
    if t.starts_with('"') {
        if !t.ends_with('"') || t.len() < 2 {
            return Err(format!("line {line_no}: unclosed double-quoted string"));
        }
        let unescaped = serde_json::from_str::<String>(t)
            .map_err(|e| format!("line {line_no}: invalid double-quoted string: {e}"))?;
        return Ok(Value::String(unescaped));
    }
    if t.starts_with('\'') {
        if !t.ends_with('\'') || t.len() < 2 {
            return Err(format!("line {line_no}: unclosed single-quoted string"));
        }
        return Ok(Value::String(t[1..t.len() - 1].replace("''", "'")));
    }
    match t {
        "null" | "~" => return Ok(Value::Null),
        "true" | "True" | "TRUE" => return Ok(Value::Bool(true)),
        "false" | "False" | "FALSE" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let cleaned = hex.replace('_', "");
        if let Ok(u) = u64::from_str_radix(&cleaned, 16) {
            return Ok(Value::Number(Number::from(u)));
        }
    }
    if let Ok(i) = t.replace('_', "").parse::<i64>() {
        return Ok(Value::Number(Number::from(i)));
    }
    if let Ok(u) = t.replace('_', "").parse::<u64>() {
        return Ok(Value::Number(Number::from(u)));
    }
    // Parse standard decimal/scientific floats (e.g. 0.1, -2.5, 1e-3); leave `.nan`/`.inf` as strings
    // so the domain loader can preserve them and fail-closed in `validate.rs`.
    let cleaned_f = t.replace('_', "");
    if (cleaned_f.contains('.') || cleaned_f.contains('e') || cleaned_f.contains('E'))
        && let Ok(f) = cleaned_f.parse::<f64>()
        && f.is_finite()
        && let Some(num) = Number::from_f64(f)
    {
        return Ok(Value::Number(num));
    }
    Ok(Value::String(t.to_string()))
}

fn parse_flow_seq(s: &str, line_no: usize) -> Result<Value, String> {
    if !s.ends_with(']') {
        return Err(format!("line {line_no}: unclosed flow sequence `[`"));
    }
    let inner = s[1..s.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let mut out = Vec::new();
    for part in split_flow_items(inner)? {
        out.push(parse_scalar_or_flow(part, line_no)?);
    }
    Ok(Value::Array(out))
}

fn parse_flow_map(s: &str, line_no: usize) -> Result<Value, String> {
    if !s.ends_with('}') {
        return Err(format!("line {line_no}: unclosed flow mapping `{{`"));
    }
    let inner = s[1..s.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let mut map = Map::new();
    for part in split_flow_items(inner)? {
        let Some((k, v)) = split_kv(part) else {
            return Err(format!(
                "line {line_no}: invalid flow mapping entry `{part}`"
            ));
        };
        map.insert(unquote_key(k)?, parse_scalar_or_flow(v, line_no)?);
    }
    Ok(Value::Object(map))
}

fn split_flow_items(inner: &str) -> Result<Vec<&str>, String> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, b) in inner.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' if in_double => escaped = true,
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'[' | b'{' if !in_single && !in_double => depth += 1,
            b']' | b'}' if !in_single && !in_double => depth -= 1,
            b',' if !in_single && !in_double && depth == 0 => {
                let item = inner[start..i].trim();
                if !item.is_empty() {
                    out.push(item);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 || in_single || in_double {
        return Err(format!(
            "unbalanced delimiters in flow expression `{inner}`"
        ));
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_block_scalar() {
        let v = parse_yaml("description: >-\n  first line\n  second line\nname: x\n").unwrap();
        assert_eq!(v["description"], "first line second line");
        assert_eq!(v["name"], "x");
    }

    #[test]
    fn literal_block_scalar_in_sequence_item() {
        let v = parse_yaml("items:\n  - evidence: |-\n      line one\n      line two\n    result: pass\n").unwrap();
        assert_eq!(v["items"][0]["evidence"], "line one\nline two");
        assert_eq!(v["items"][0]["result"], "pass");
    }

    #[test]
    fn block_scalar_blank_line_and_default_chomping() {
        let v = parse_yaml("text: >\n  para one\n\n  para two\nother: 1\n").unwrap();
        assert_eq!(v["text"], "para one\npara two\n");
        assert_eq!(v["other"], 1);
    }
}
