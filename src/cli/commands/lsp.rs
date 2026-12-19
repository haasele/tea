//! `tea lsp`: a small Language Server Protocol server over stdio.
//!
//! It publishes the diagnostics of `tea check --json` (including the Hydro
//! Semantics `HYD04xx` rules when the project's `hydro.toml` activates them)
//! for every opened or saved Python (`.py`) and Hydro (`.hy`) file. Editors
//! that cannot run a command per file (Zed) use it as their language server;
//! the VS Code and IntelliJ plugins call `tea check --json` directly.
//!
//! Scope is deliberately small: `initialize`, `shutdown`/`exit`, the
//! `textDocument/didOpen|didSave|didClose` notifications and
//! `textDocument/publishDiagnostics`. The document text on disk is what is
//! checked, so unsaved edits show up after the next save.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{json, Value};

use super::lsp_complete::{composable_items, toml_items};

use crate::cli::args::Verbosity;
use crate::cli::{CliError, CliResult};

pub(crate) fn cmd_lsp(_args: &[OsString], _verbosity: Verbosity) -> CliResult {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    let mut server = Server::default();
    let io_error = |error: io::Error| CliError::new(1, format!("tea: lsp: {error}"));
    while let Some(message) = read_message(&mut input).map_err(io_error)? {
        if server.handle(&message, &mut output).map_err(io_error)? {
            break;
        }
    }
    Ok(if server.shutdown_requested {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

#[derive(Default)]
struct Server {
    shutdown_requested: bool,
    /// Files with published diagnostics, so `didClose` can clear them.
    published: HashMap<String, usize>,
    /// Text of open documents (full sync), used for completion.
    documents: HashMap<String, String>,
}

impl Server {
    /// Handles one message; returns `true` after `exit`.
    fn handle(&mut self, message: &Value, out: &mut impl Write) -> io::Result<bool> {
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        match method {
            "initialize" => respond(
                out,
                id,
                json!({
                    "capabilities": {
                        "textDocumentSync": {
                            "openClose": true,
                            "change": 1,
                            "save": { "includeText": false }
                        },
                        "completionProvider": { "triggerCharacters": [".", " ", "[", "="] }
                    },
                    "serverInfo": { "name": "tea", "version": env!("CARGO_PKG_VERSION") }
                }),
            )?,
            "shutdown" => {
                self.shutdown_requested = true;
                respond(out, id, Value::Null)?;
            }
            "exit" => return Ok(true),
            "textDocument/didChange" => {
                let uri = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str);
                let text = message
                    .pointer("/params/contentChanges")
                    .and_then(Value::as_array)
                    .and_then(|changes| changes.last())
                    .and_then(|change| change.get("text"))
                    .and_then(Value::as_str);
                if let (Some(uri), Some(text)) = (uri, text) {
                    self.documents.insert(uri.to_string(), text.to_string());
                }
            }
            "textDocument/completion" => {
                let uri = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let line = message
                    .pointer("/params/position/line")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let character = message
                    .pointer("/params/position/character")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let items = self.complete(uri, line, character);
                respond(out, id, json!({ "isIncomplete": false, "items": items }))?;
            }
            "textDocument/didOpen" => {
                if let (Some(uri), Some(text)) = (
                    message
                        .pointer("/params/textDocument/uri")
                        .and_then(Value::as_str),
                    message
                        .pointer("/params/textDocument/text")
                        .and_then(Value::as_str),
                ) {
                    self.documents.insert(uri.to_string(), text.to_string());
                }
                if let Some(uri) = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                {
                    self.check(uri, out)?;
                }
            }
            "textDocument/didSave" => {
                if let Some(uri) = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                {
                    self.check(uri, out)?;
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                {
                    self.documents.remove(uri);
                    if self.published.remove(uri).is_some() {
                        publish(out, uri, Vec::new())?;
                    }
                }
            }
            _ => {
                // Unknown requests must still be answered; notifications are ignored.
                if let Some(id) = id {
                    respond_error(out, Some(id), -32601, "method not found")?;
                }
            }
        }
        Ok(false)
    }

    fn complete(&self, uri: &str, line: usize, character: usize) -> Vec<Value> {
        let Some(path) = uri_to_path(uri) else {
            return Vec::new();
        };
        let text = match self.documents.get(uri) {
            Some(text) => text.clone(),
            None => std::fs::read_to_string(&path).unwrap_or_default(),
        };
        if path.file_name().and_then(|n| n.to_str()) == Some("hydro.toml") {
            return toml_items(&text, line, character);
        }
        if !is_source(&path) {
            return Vec::new();
        }
        let Some(root) = project_root(&path) else {
            return Vec::new();
        };
        composable_items(&root, text.lines().nth(line).unwrap_or(""), character)
    }

    fn check(&mut self, uri: &str, out: &mut impl Write) -> io::Result<()> {
        let Some(path) = uri_to_path(uri) else {
            return Ok(());
        };
        if !is_source(&path) {
            return Ok(());
        }
        let diagnostics = run_check(&path);
        self.published.insert(uri.to_string(), diagnostics.len());
        publish(out, uri, diagnostics)
    }
}

fn is_source(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()), Some("py" | "hy"))
}

/// Runs `tea check --json <file>` and converts the result to LSP diagnostics.
fn run_check(path: &Path) -> Vec<Value> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let root = project_root(path);
    let output = Command::new(exe)
        .args(["check", "--json", "--no-color"])
        .arg(path)
        .current_dir(
            root.as_deref()
                .unwrap_or_else(|| path.parent().unwrap_or(Path::new("."))),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stderr);
    let source = std::fs::read_to_string(path).unwrap_or_default();
    parse_check_output(&text, &source, path, root.as_deref())
}

/// Nearest directory above `path` that holds a `hydro.toml`.
fn project_root(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .skip(1)
        .find(|dir| dir.join("hydro.toml").is_file())
        .map(Path::to_path_buf)
}

/// Converts the JSON array printed by `tea check --json` into LSP diagnostics
/// for `path`, mapping 1-based byte columns to 0-based UTF-16 columns.
pub(crate) fn parse_check_output(
    stderr: &str,
    source: &str,
    path: &Path,
    root: Option<&Path>,
) -> Vec<Value> {
    let (Some(start), Some(end)) = (stderr.find('['), stderr.rfind(']')) else {
        return Vec::new();
    };
    if end < start {
        return Vec::new();
    }
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&stderr[start..=end]) else {
        return Vec::new();
    };
    let lines: Vec<&str> = source.lines().collect();
    let base = root.or_else(|| path.parent()).unwrap_or(Path::new("."));
    let mut out = Vec::new();
    for item in items {
        let (Some(line), Some(col)) = (
            item.get("line").and_then(Value::as_u64),
            item.get("col").and_then(Value::as_u64),
        ) else {
            continue;
        };
        if let Some(file) = item.get("file").and_then(Value::as_str) {
            if base.join(file) != path && Path::new(file) != path {
                continue;
            }
        }
        let row = line.saturating_sub(1) as usize;
        let text = lines.get(row).copied().unwrap_or("");
        let start_col = byte_col_to_utf16(text, col);
        let mut end_col = match item.get("end_col").and_then(Value::as_u64) {
            Some(end_col) if end_col > col => byte_col_to_utf16(text, end_col),
            _ => start_col,
        };
        if end_col <= start_col {
            end_col = start_col + 1;
        }
        let code = item.get("code").and_then(Value::as_str).unwrap_or("");
        let message = item
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("diagnostic");
        let message = match item.get("help").and_then(Value::as_str) {
            Some(help) => format!("{message}\nhelp: {help}"),
            None => message.to_string(),
        };
        out.push(json!({
            "range": {
                "start": { "line": row, "character": start_col },
                "end": { "line": row, "character": end_col }
            },
            "severity": 1,
            "code": code,
            "source": "tea",
            "message": message
        }));
    }
    out
}

/// 1-based byte column to a 0-based UTF-16 code-unit index within `line`.
pub(crate) fn byte_col_to_utf16(line: &str, col: u64) -> usize {
    let target = col.saturating_sub(1) as usize;
    let mut bytes = 0usize;
    let mut units = 0usize;
    for ch in line.chars() {
        if bytes >= target {
            break;
        }
        bytes += ch.len_utf8();
        units += ch.len_utf16();
    }
    units
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    Some(PathBuf::from(percent_decode(rest)))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn publish(out: &mut impl Write, uri: &str, diagnostics: Vec<Value>) -> io::Result<()> {
    write_message(
        out,
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": { "uri": uri, "diagnostics": diagnostics }
        }),
    )
}

fn respond(out: &mut impl Write, id: Option<Value>, result: Value) -> io::Result<()> {
    match id {
        Some(id) => write_message(
            out,
            &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        ),
        None => Ok(()),
    }
}

fn respond_error(
    out: &mut impl Write,
    id: Option<Value>,
    code: i64,
    message: &str,
) -> io::Result<()> {
    write_message(
        out,
        &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    )
}

fn write_message(out: &mut impl Write, value: &Value) -> io::Result<()> {
    let body = value.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    out.flush()
}

/// Reads one `Content-Length`-framed JSON message; `None` at end of input.
fn read_message(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = value.trim().parse().ok();
        }
    }
    let Some(length) = length else {
        return Ok(Some(Value::Null));
    };
    let mut body = vec![0u8; length];
    input.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body).ok().or(Some(Value::Null)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_converted_from_bytes_to_utf16() {
        assert_eq!(byte_col_to_utf16("abc", 3), 2);
        assert_eq!(byte_col_to_utf16("é=1", 4), 2);
        assert_eq!(byte_col_to_utf16("😀x", 5), 2);
    }

    #[test]
    fn check_output_becomes_lsp_diagnostics() {
        let stderr = r#"[{"file":"a.hy","line":2,"col":7,"end_col":12,"code":"HYD0403","message":"unknown composable namespace","help":"write a composable"}]"#;
        let path = Path::new("/p/a.hy");
        let list = parse_check_output(
            stderr,
            "x = 1\nprint(run greeting())\n",
            path,
            Some(Path::new("/p")),
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["code"], "HYD0403");
        assert_eq!(list[0]["range"]["start"]["line"], 1);
        assert_eq!(list[0]["range"]["start"]["character"], 6);
        assert_eq!(list[0]["range"]["end"]["character"], 11);
        assert!(list[0]["message"]
            .as_str()
            .unwrap()
            .contains("help: write a composable"));
    }

    #[test]
    fn diagnostics_of_other_files_are_dropped() {
        let stderr = r#"[{"file":"b.hy","line":1,"col":1,"code":"HYD0405","message":"m"}]"#;
        let list = parse_check_output(stderr, "x\n", Path::new("/p/a.hy"), Some(Path::new("/p")));
        assert!(list.is_empty());
    }

    #[test]
    fn uris_decode_to_paths() {
        assert_eq!(
            uri_to_path("file:///tmp/a%20b.hy"),
            Some(PathBuf::from("/tmp/a b.hy"))
        );
        assert_eq!(uri_to_path("http://x"), None);
    }

    #[test]
    fn framing_round_trips() {
        let mut buffer = Vec::new();
        write_message(
            &mut buffer,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        )
        .unwrap();
        let mut reader = io::BufReader::new(buffer.as_slice());
        let message = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(message["method"], "initialize");
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn initialize_then_shutdown() {
        let mut server = Server::default();
        let mut out = Vec::new();
        let exit = server
            .handle(&json!({"id":1,"method":"initialize"}), &mut out)
            .unwrap();
        assert!(!exit);
        assert!(String::from_utf8(out.clone())
            .unwrap()
            .contains("textDocumentSync"));
        server
            .handle(&json!({"id":2,"method":"shutdown"}), &mut out)
            .unwrap();
        assert!(server.shutdown_requested);
        assert!(server.handle(&json!({"method":"exit"}), &mut out).unwrap());
    }
}
