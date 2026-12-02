use serde_json::Value;

/// Emit a JSON `Value` as PyYAML `yaml.safe_dump(..., sort_keys=False)`-compatible YAML.
pub fn dump_yaml(val: &Value) -> String {
    let mut out = String::new();
    emit_value(val, 0, false, &mut out);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn needs_single_quotes(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let low = s.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "null" | "~" | "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n"
    ) {
        return true;
    }
    // Looks like int or float (e.g. "1.2", "0.10", "123") — PyYAML quotes numeric strings!
    if s.parse::<i64>().is_ok() || s.parse::<f64>().is_ok() {
        return true;
    }
    if s.starts_with([
        '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@',
        '`', ' ',
    ]) || s.ends_with(' ')
    {
        return true;
    }
    s.contains(": ") || s.contains(" #") || s.contains('\n') || s.contains('\t')
}

fn format_scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            if needs_single_quotes(s) {
                format!("'{}'", s.replace('\'', "''"))
            } else {
                s.clone()
            }
        }
        Value::Array(a) if a.is_empty() => "[]".to_string(),
        Value::Object(m) if m.is_empty() => "{}".to_string(),
        _ => v.to_string(),
    }
}

fn emit_value(v: &Value, indent: usize, inline_first: bool, out: &mut String) {
    let pad = " ".repeat(indent);
    match v {
        Value::Object(map) if !map.is_empty() => {
            for (idx, (k, val)) in map.iter().enumerate() {
                if !(idx == 0 && inline_first) {
                    out.push_str(&pad);
                }
                let key_str = if needs_single_quotes(k) {
                    format!("'{}'", k.replace('\'', "''"))
                } else {
                    k.clone()
                };
                match val {
                    Value::Object(m) if !m.is_empty() => {
                        out.push_str(&key_str);
                        out.push_str(":\n");
                        emit_value(val, indent + 2, false, out);
                    }
                    Value::Array(a) if !a.is_empty() => {
                        out.push_str(&key_str);
                        out.push_str(":\n");
                        // PyYAML safe_dump places sequence items at the same indent as the map key!
                        emit_value(val, indent, false, out);
                    }
                    _ => {
                        out.push_str(&key_str);
                        out.push_str(": ");
                        out.push_str(&format_scalar(val));
                        out.push('\n');
                    }
                }
            }
        }
        Value::Array(arr) if !arr.is_empty() => {
            for (idx, item) in arr.iter().enumerate() {
                if !(idx == 0 && inline_first) {
                    out.push_str(&pad);
                }
                match item {
                    Value::Object(m) if !m.is_empty() => {
                        out.push_str("- ");
                        emit_value(item, indent + 2, true, out);
                    }
                    Value::Array(a) if !a.is_empty() => {
                        out.push_str("- ");
                        emit_value(item, indent + 2, true, out);
                    }
                    _ => {
                        out.push_str("- ");
                        out.push_str(&format_scalar(item));
                        out.push('\n');
                    }
                }
            }
        }
        _ => {
            if !inline_first {
                out.push_str(&pad);
            }
            out.push_str(&format_scalar(v));
            out.push('\n');
        }
    }
}
