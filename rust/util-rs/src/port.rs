//! The Rust port of `src/west/util.py`.

#![forbid(unsafe_code)]

use serde_json::Value;
use std::env;
use std::path::{Component, Path, PathBuf};

fn path_str(v: &Value) -> Result<String, String> {
    let p = v.as_str().or_else(|| v.as_object()?.get("$path")?.as_str());
    p.map(String::from)
        .ok_or_else(|| "TypeError: expected str, bytes or os.PathLike object".into())
}

fn norm_path(raw: &str) -> String {
    let mut s = raw
        .split('/')
        .filter(|x| !x.is_empty() && *x != ".")
        .collect::<Vec<_>>()
        .join("/");
    if raw.starts_with('/') {
        s.insert(0, '/');
    } else if s.is_empty() {
        s.push('.');
    }
    s
}

fn resolve_path(p: &Path) -> Result<PathBuf, String> {
    let mut base = if p.is_absolute() {
        p.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("OSError: {e}"))?
            .join(p)
    };
    let mut tail = Vec::new();
    while !base.exists()
        && let Some(n) = base.file_name()
    {
        tail.push(n.to_os_string());
        if !base.pop() {
            break;
        }
    }
    let mut full = base.canonicalize().unwrap_or(base);
    tail.into_iter().rev().for_each(|x| full.push(x));
    let mut out = PathBuf::new();
    for c in full.components() {
        if c == Component::ParentDir {
            out.pop();
        } else if c != Component::CurDir {
            out.push(c.as_os_str());
        }
    }
    Ok(out)
}

fn item_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Object(m) if m.len() == 1 && m.contains_key("$path") => {
            m["$path"].as_str().map(norm_path).unwrap_or_default()
        }
        _ => v.to_string(),
    }
}

/// Port of `escapes_directory` (`src/west/util.py:34`).
pub fn escapes_directory(path: Value, directory: Value) -> Result<bool, String> {
    Ok(resolve_path(Path::new(&path_str(&path)?))?
        .strip_prefix(resolve_path(Path::new(&path_str(&directory)?))?)
        .is_err())
}

/// Port of `quote_sh_list` (`src/west/util.py:60`).
pub fn quote_sh_list(cmd: Value) -> Result<String, String> {
    let items: Vec<String> = match cmd {
        Value::Array(a) => a.iter().map(item_str).collect(),
        Value::String(s) => s.chars().map(String::from).collect(),
        Value::Object(m) if m.len() == 1 && m.keys().next().is_some_and(|k| k.starts_with('$')) => {
            if let Some(a) = ["$tuple", "$set", "$bytes"]
                .iter()
                .find_map(|k| m.get(*k)?.as_array())
            {
                a.iter().map(item_str).collect()
            } else if let Some(a) = m.get("$dict").and_then(Value::as_array) {
                a.iter().filter_map(|p| p.get(0)).map(item_str).collect()
            } else {
                return Err("TypeError: object is not iterable".into());
            }
        }
        Value::Object(m) => m.keys().cloned().collect(),
        _ => return Err("TypeError: object is not iterable".into()),
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    };
    Ok(items
        .into_iter()
        .map(|s| {
            if ok(&s) {
                s
            } else {
                format!("'{}'", s.replace('\'', "'\"'\"'"))
            }
        })
        .collect::<Vec<_>>()
        .join(" "))
}

/// Port of `wrap` (`src/west/util.py:65`).
pub fn wrap(text: String, indent: String) -> Result<Vec<String>, String> {
    let (mut m, mut col) = (String::with_capacity(text.len()), 0usize);
    for ch in text.chars() {
        if ch == '\t' {
            let sp = 8 - (col % 8);
            m.push_str(&" ".repeat(sp));
            col += sp;
        } else {
            m.push(if "\n\r\x0b\x0c".contains(ch) { ' ' } else { ch });
            col = if ch == '\n' || ch == '\r' { 0 } else { col + 1 };
        }
    }
    let cs: Vec<char> = m.chars().collect();
    let (mut chunks, mut i, n) = (Vec::new(), 0, cs.len());
    while i < n {
        let (st, ws) = (i, cs[i].is_whitespace());
        while i < n && cs[i].is_whitespace() == ws {
            i += 1;
        }
        let (mut cur, mut pos) = (st, st);
        while !ws && pos < i {
            if cs[pos] != '-' {
                pos += 1;
                continue;
            }
            let end = (pos..i).find(|&k| cs[k] != '-').unwrap_or(i);
            let w = |c: char| c.is_alphanumeric() || c == '_';
            if pos > st && end < i && end - pos >= 2 && w(cs[pos - 1]) && w(cs[end]) {
                if cur < pos {
                    chunks.push(cs[cur..pos].iter().collect::<String>());
                }
                chunks.push(cs[pos..end].iter().collect());
                cur = end;
            } else if pos > st
                && end < i
                && end - pos == 1
                && cs[pos - 1].is_alphanumeric()
                && cs[end].is_alphabetic()
            {
                chunks.push(cs[cur..end].iter().collect());
                cur = end;
            }
            pos = end;
        }
        if cur < i {
            chunks.push(cs[cur..i].iter().collect());
        }
    }
    chunks.reverse();
    let (mut lines, w) = (Vec::new(), 70 - indent.chars().count() as isize);
    while !chunks.is_empty() {
        let (mut cur, mut len) = (Vec::new(), 0isize);
        if !lines.is_empty() && chunks.last().is_some_and(|c| c.trim().is_empty()) {
            chunks.pop();
        }
        while chunks
            .last()
            .is_some_and(|s| len + s.chars().count() as isize <= w)
            && let Some(p) = chunks.pop()
        {
            len += p.chars().count() as isize;
            cur.push(p);
        }
        if chunks
            .last()
            .is_some_and(|s| s.chars().count() as isize > w)
            && let Some(word) = chunks.pop()
        {
            let ws: Vec<char> = word.chars().collect();
            let sp = (if w < 1 { 1 } else { (w - len) as usize }).min(ws.len());
            if sp > 0 {
                cur.push(ws[..sp].iter().collect());
                if sp < ws.len() {
                    chunks.push(ws[sp..].iter().collect());
                }
            } else {
                chunks.push(word);
            }
        }
        if cur.last().is_some_and(|c| c.trim().is_empty()) {
            cur.pop();
        }
        if !cur.is_empty() {
            lines.push(format!("{indent}{}", cur.concat()));
        }
    }
    Ok(lines)
}

/// Port of `west_dir` (`src/west/util.py:74`).
pub fn west_dir(start: Option<Value>) -> Result<String, String> {
    let falsy = |v: &Value| {
        matches!(v, Value::Null | Value::Bool(false))
            || v.as_f64() == Some(0.0)
            || v.as_str() == Some("")
            || v.as_array().is_some_and(Vec::is_empty)
            || v.as_object()
                .is_some_and(|m| m.is_empty() || m.contains_key("$undefined"))
    };
    let mut cur = match start {
        Some(ref v) if !falsy(v) => PathBuf::from(path_str(v)?),
        _ => env::current_dir().map_err(|e| format!("OSError: {e}"))?,
    };
    let mut fb = true;
    loop {
        if cur.join(".west").is_dir() {
            return Ok(cur.join(".west").to_string_lossy().into_owned());
        }
        if let Some(p) = cur.parent()
            && p != cur
        {
            cur = p.to_path_buf();
        } else if fb
            && let Ok(zb) = env::var("ZEPHYR_BASE")
            && !zb.is_empty()
        {
            cur = PathBuf::from(zb);
            fb = false;
        } else {
            return Err("west.util.WestNotFound: Could not find a west workspace in this or any parent directory".into());
        }
    }
}

/// Port of `expand_path` (`src/west/util.py:109`).
pub fn expand_path(path: Value) -> Result<PathBuf, String> {
    let raw = path_str(&path)?;
    if let Ok(h) = env::var("HOME") {
        if raw == "~" {
            return Ok(PathBuf::from(h));
        }
        if let Some(r) = raw.strip_prefix("~/") {
            return Ok(PathBuf::from(h).join(r));
        }
    }
    Ok(PathBuf::from(norm_path(&raw)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn util_suite() {
        assert!(!escapes_directory(json!("/tmp/a/b"), json!("/tmp/a")).expect("ok"));
        assert!(escapes_directory(json!("/tmp/a/../c"), json!("/tmp/a")).expect("ok"));
        assert!(escapes_directory(json!(123), json!("/tmp")).is_err());
        assert_eq!(quote_sh_list(json!(["a", "b c"])).expect("ok"), "a 'b c'");
        assert_eq!(quote_sh_list(json!({"a": "b"})).expect("ok"), "a");
        assert_eq!(quote_sh_list(json!("xy")).expect("ok"), "x y");
        assert_eq!(wrap("hi".into(), " ".into()).expect("ok"), vec![" hi"]);
        assert!(wrap(String::new(), " ".into()).expect("ok").is_empty());
        assert!(west_dir(Some(json!("/tmp"))).is_err());
        assert_eq!(
            expand_path(json!("/a/./b")).expect("ok"),
            PathBuf::from("/a/b")
        );
        assert!(expand_path(json!(null)).is_err());
    }
}
