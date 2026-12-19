//! Completion data for `tea lsp`: global composable addresses for `.hy`
//! sources and the documented `hydro.toml` sections, keys and values.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const KIND_FUNCTION: u32 = 3;
const KIND_MODULE: u32 = 9;
const KIND_PROPERTY: u32 = 10;
const KIND_VALUE: u32 = 12;
const KIND_STRUCT: u32 = 22;

/// A composable function: `address` is `namespace.function`; `short` is the
/// shorthand address (`greeting`) when the function repeats the file name.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Composable {
    pub address: String,
    pub short: Option<String>,
    pub signature: String,
    pub file: String,
}

/// Collects every top-level `def` of `composables/**/*.hy|py` below `root`.
pub(crate) fn scan_composables(root: &Path) -> Vec<Composable> {
    let base = root.join("composables");
    let mut files = Vec::new();
    walk(&base, &mut files);
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let Ok(relative) = file.strip_prefix(&base) else {
            continue;
        };
        let mut parts: Vec<String> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let Some(last) = parts.pop() else { continue };
        let Some(stem) = last
            .strip_suffix(".hy")
            .or_else(|| last.strip_suffix(".py"))
        else {
            continue;
        };
        if stem != "__init__" {
            parts.push(stem.to_string());
        }
        let namespace = parts.join(".");
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for (name, signature) in top_level_defs(&text) {
            if name.starts_with('_') {
                continue;
            }
            let address = if namespace.is_empty() {
                name.clone()
            } else {
                format!("{namespace}.{name}")
            };
            let short = (parts.last().map(String::as_str) == Some(name.as_str()))
                .then(|| namespace.clone());
            out.push(Composable {
                address,
                short,
                signature,
                file: format!(
                    "composables/{}",
                    relative.to_string_lossy().replace('\\', "/")
                ),
            });
        }
    }
    out
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "__pycache__" {
            continue;
        }
        if path.is_dir() {
            walk(&path, files);
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("hy" | "py")) {
            files.push(path);
        }
    }
}

/// `(name, "(params)")` of every column-0 `def`/`async def` in `text`.
pub(crate) fn top_level_defs(text: &str) -> Vec<(String, String)> {
    let mut defs = Vec::new();
    for line in text.lines() {
        let rest = line
            .strip_prefix("async def ")
            .or_else(|| line.strip_prefix("def "));
        let Some(rest) = rest else { continue };
        let Some(open) = rest.find('(') else { continue };
        let name = rest[..open].trim();
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let tail = &rest[open..];
        let signature = match tail.rfind(')') {
            Some(close) => tail[..=close].to_string(),
            None => tail.trim_end_matches(':').to_string(),
        };
        defs.push((name.to_string(), signature));
    }
    defs
}

/// Completion items for a `.hy`/`.py` document at (`line`, `character`).
/// Composables are offered after `run ` and while typing a dotted address.
pub(crate) fn composable_items(root: &Path, line_text: &str, character: usize) -> Vec<Value> {
    let prefix: String = line_text.chars().take(character).collect();
    let trimmed = prefix.trim_start();
    let after_run = trimmed
        .rsplit_once("run ")
        .map(|(before, _)| {
            before.is_empty()
                || !before
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .unwrap_or(false);
    let mut items = Vec::new();
    for c in scan_composables(root) {
        let detail = format!("{}{}", c.address, c.signature);
        let documentation = format!("composable in `{}`", c.file);
        let mut push = |label: &str| {
            items.push(json!({
                "label": label,
                "kind": KIND_FUNCTION,
                "detail": detail,
                "documentation": documentation,
                // Composables first when the user typed `run `.
                "sortText": format!("{}{label}", if after_run { "0" } else { "5" }),
                "insertText": label,
            }));
        };
        push(&c.address);
        if let Some(short) = &c.short {
            push(short);
        }
    }
    items
}

const SECTIONS: &[(&str, &str)] = &[
    (
        "project",
        "Project name and the `semantics = \"hydro\"` switch",
    ),
    ("types", "Type mode (`strict`, `implied`, `none`)"),
    ("app", "Application entry module"),
    ("conventions", "Naming conventions"),
    ("build", "Build options such as dead-code pruning"),
    ("targets.dev", "Named way to run or build the project"),
];

fn keys_of(section: &str) -> &'static [(&'static str, &'static str)] {
    match section {
        "project" => &[("name", "\"demo\""), ("semantics", "\"hydro\"")],
        "types" => &[("mode", "\"strict\"")],
        "app" => &[("entry", "\"executors.main\"")],
        "build" => &[("prune", "true")],
        s if s.starts_with("targets.") => &[
            ("entry", "\"executors.main\""),
            ("mode", "\"infuse\""),
            ("output", "\"dist/app\""),
            ("args", "[]"),
        ],
        _ => &[],
    }
}

fn values_of(section: &str, key: &str) -> &'static [&'static str] {
    match (section, key) {
        ("project", "semantics") => &["\"hydro\""],
        ("types", "mode") => &["\"strict\"", "\"implied\"", "\"none\""],
        ("build", "prune") => &["true", "false"],
        (s, "mode") if s.starts_with("targets.") => &["\"infuse\"", "\"brew\""],
        _ => &[],
    }
}

/// Completion items for `hydro.toml` at (`line`, `character`) of `text`.
pub(crate) fn toml_items(text: &str, line: usize, character: usize) -> Vec<Value> {
    let mut section = String::new();
    for (index, raw) in text.lines().enumerate() {
        if index >= line {
            break;
        }
        let t = raw.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            section = name.trim().to_string();
        }
    }
    let current = text.lines().nth(line).unwrap_or("");
    let prefix: String = current.chars().take(character).collect();
    let trimmed = prefix.trim_start();
    if trimmed.starts_with('[') {
        return SECTIONS
            .iter()
            .map(|(name, doc)| json!({"label": name, "kind": KIND_STRUCT, "detail": doc, "insertText": name}))
            .collect();
    }
    if let Some((key, _)) = trimmed.split_once('=') {
        return values_of(&section, key.trim())
            .iter()
            .map(|v| json!({"label": v, "kind": KIND_VALUE, "insertText": v}))
            .collect();
    }
    let mut items: Vec<Value> = keys_of(&section)
        .iter()
        .map(|(key, example)| {
            json!({"label": key, "kind": KIND_PROPERTY, "detail": format!("{key} = {example}"),
                   "insertText": format!("{key} = {example}")})
        })
        .collect();
    if trimmed.is_empty() {
        items.extend(SECTIONS.iter().map(|(name, doc)| {
            json!({"label": format!("[{name}]"), "kind": KIND_MODULE, "detail": doc,
                   "insertText": format!("[{name}]")})
        }));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tea-lsp-complete-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("composables/network")).unwrap();
        fs::write(
            dir.join("composables/greeting.hy"),
            "def greeting(name: str) -> str:\n    return name\n\ndef _hidden():\n    pass\n",
        )
        .unwrap();
        fs::write(
            dir.join("composables/network/reuse_tcp.py"),
            "async def connect(host: str, port: int):\n    pass\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn defs_are_found_at_column_zero_only() {
        let defs = top_level_defs(
            "def a(x):\n    def inner(y):\n        pass\nasync def b():\n    pass\n",
        );
        assert_eq!(
            defs.iter().map(|d| d.0.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(defs[0].1, "(x)");
    }

    #[test]
    fn composables_get_addresses_and_shorthand() {
        let list = scan_composables(&project());
        let addresses: Vec<_> = list.iter().map(|c| c.address.as_str()).collect();
        assert_eq!(
            addresses,
            ["greeting.greeting", "network.reuse_tcp.connect"]
        );
        assert_eq!(list[0].short.as_deref(), Some("greeting"));
        assert_eq!(list[1].short, None);
    }

    #[test]
    fn run_context_sorts_composables_first() {
        let items = composable_items(&project(), "x = run gr", 10);
        let labels: Vec<_> = items.iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"greeting") && labels.contains(&"greeting.greeting"));
        assert!(items[0]["sortText"].as_str().unwrap().starts_with('0'));
    }

    #[test]
    fn toml_sections_keys_and_values() {
        let text = "[project]\nname = \"a\"\n\n[types]\nmode = \n[targets.dev]\n\n";
        let sections = toml_items(text, 2, 0);
        assert!(sections.iter().any(|i| i["label"] == "name"));
        assert!(sections.iter().any(|i| i["label"] == "[types]"));
        let values = toml_items(text, 4, 7);
        assert!(values.iter().any(|i| i["label"] == "\"implied\""));
        let target = toml_items(text, 6, 0);
        assert!(target.iter().any(|i| i["label"] == "output"));
        assert!(toml_items("[", 0, 1).iter().any(|i| i["label"] == "app"));
    }
}
