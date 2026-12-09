//! Lightweight Pawn .inc / .pwn scanner: natives, forwards, defines, includes.
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct NativeParam {
    pub name: String,
    pub type_hint: String,
    /// true = & / out parameter (visual output pin)
    pub is_ref: bool,
    /// const string[] etc — input only
    pub is_const: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NativeDecl {
    pub name: String,
    pub return_type: String,
    pub params: Vec<NativeParam>,
    pub source_file: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct DefineDecl {
    pub name: String,
    pub value: String,
    pub source_file: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct IncFileInfo {
    pub path: String,
    pub name: String,
    pub natives: Vec<NativeDecl>,
    pub forwards: Vec<NativeDecl>,
    pub defines: Vec<DefineDecl>,
    pub includes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IncIndex {
    pub files: Vec<IncFileInfo>,
    pub natives: Vec<NativeDecl>,
    pub defines: Vec<DefineDecl>,
}

fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut line_comment = false;
    let mut block_comment = false;
    while i < bytes.len() {
        let c = bytes[i] as char;
        let n = if i + 1 < bytes.len() {
            bytes[i + 1] as char
        } else {
            '\0'
        };
        if line_comment {
            if c == '\n' {
                line_comment = false;
                out.push('\n');
            }
            i += 1;
            continue;
        }
        if block_comment {
            if c == '*' && n == '/' {
                block_comment = false;
                i += 2;
                continue;
            }
            if c == '\n' {
                out.push('\n');
            }
            i += 1;
            continue;
        }
        if c == '/' && n == '/' {
            line_comment = true;
            i += 2;
            continue;
        }
        if c == '/' && n == '*' {
            block_comment = true;
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn parse_params(raw: &str) -> Vec<NativeParam> {
    let raw = raw.trim();
    if raw.is_empty() {
        return vec![];
    }
    raw.split(',')
        .map(|p| {
            let p = p.trim();
            let is_ref = p.contains('&');
            let is_const = p.contains("const");
            // out string buffers: name[] without const often out
            let array_out = p.contains("[]") && !is_const && is_ref;
            let type_hint = if p.contains("Float") || p.contains("float") {
                "float".into()
            } else if p.contains("bool") {
                "boolean".into()
            } else if p.contains("[]")
                || p.contains("string")
                || p.contains("format")
                || p.contains("cmdtext")
                || p.contains("text")
            {
                "string".into()
            } else if p.contains("...") {
                "varargs".into()
            } else {
                "integer".into()
            };
            let mut name = p.split_whitespace().last().unwrap_or("arg").to_string();
            // strip tag:Name
            if let Some(idx) = name.rfind(':') {
                name = name[idx + 1..].to_string();
            }
            name = name
                .trim_matches(|c: char| c == '&' || c == '[' || c == ']' || c == ':')
                .to_string();
            // treat & params as ref outputs
            let is_ref = is_ref || array_out;
            NativeParam {
                name,
                type_hint,
                is_ref,
                is_const,
            }
        })
        .collect()
}

fn parse_native_line(
    line: &str,
    source: &str,
    line_no: usize,
    is_forward: bool,
) -> Option<NativeDecl> {
    let key = if is_forward { "forward " } else { "native " };
    let rest = line.trim().strip_prefix(key)?.trim();
    let rest = rest.trim_end_matches(';').trim();
    // return type tag: Float:Name( or Name(
    let (return_type, after_ret) = if let Some(idx) = rest.find(':') {
        // careful: only tag before name
        let maybe_tag = &rest[..idx];
        if !maybe_tag.contains('(') && maybe_tag.chars().all(|c| c.is_alphanumeric() || c == '_') {
            (maybe_tag.to_string(), &rest[idx + 1..])
        } else {
            ("integer".into(), rest)
        }
    } else {
        ("integer".into(), rest)
    };
    let open = after_ret.find('(')?;
    let close = after_ret.rfind(')')?;
    let name = after_ret[..open].trim().to_string();
    if name.is_empty() {
        return None;
    }
    let params = parse_params(&after_ret[open + 1..close]);
    let return_type = match return_type.as_str() {
        "Float" => "float".into(),
        "bool" => "boolean".into(),
        other => {
            if other == "integer" {
                "integer".into()
            } else {
                other.to_lowercase()
            }
        }
    };
    Some(NativeDecl {
        name,
        return_type,
        params,
        source_file: source.into(),
        line: line_no,
    })
}

pub fn parse_inc_source(source: &str, path: &str) -> IncFileInfo {
    let cleaned = strip_comments(source);
    let name = Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .to_string();

    let mut natives = vec![];
    let mut forwards = vec![];
    let mut defines = vec![];
    let mut includes = vec![];

    for (i, line) in cleaned.lines().enumerate() {
        let line_no = i + 1;
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with("#include") {
            let inc = t
                .trim_start_matches("#include")
                .trim()
                .trim_matches(|c| c == '<' || c == '>' || c == '"' || c == '\'')
                .to_string();
            if !inc.is_empty() {
                includes.push(inc);
            }
            continue;
        }
        if t.starts_with("#define") {
            let rest = t.trim_start_matches("#define").trim();
            let mut parts = rest.splitn(2, char::is_whitespace);
            if let Some(n) = parts.next() {
                let v = parts.next().unwrap_or("").trim().to_string();
                defines.push(DefineDecl {
                    name: n.to_string(),
                    value: v,
                    source_file: path.into(),
                });
            }
            continue;
        }
        if t.starts_with("native ") {
            if let Some(n) = parse_native_line(t, path, line_no, false) {
                natives.push(n);
            }
            continue;
        }
        if t.starts_with("forward ") {
            if let Some(n) = parse_native_line(t, path, line_no, true) {
                forwards.push(n);
            }
        }
    }

    IncFileInfo {
        path: path.into(),
        name,
        natives,
        forwards,
        defines,
        includes,
    }
}

pub fn parse_inc_file(path: &Path) -> Result<IncFileInfo, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    Ok(parse_inc_source(&src, &path.display().to_string()))
}

/// Scan directories for .inc files (non-recursive optional depth)
pub fn index_include_dirs(dirs: &[PathBuf]) -> IncIndex {
    let mut files = vec![];
    let mut seen = HashSet::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_symlink() || !file_type.is_file() {
                continue;
            }

            let p = entry.path();

            if p.extension().and_then(|e| e.to_str()) != Some("inc") {
                continue;
            }
            let key = p.display().to_string();
            if !seen.insert(key.clone()) {
                continue;
            }
            if let Ok(info) = parse_inc_file(&p) {
                files.push(info);
            }
        }
    }
    let mut natives = vec![];
    let mut defines = vec![];
    for f in &files {
        natives.extend(f.natives.clone());
        defines.extend(f.defines.clone());
    }
    natives.sort_by(|a, b| a.name.cmp(&b.name));
    IncIndex {
        files,
        natives,
        defines,
    }
}
