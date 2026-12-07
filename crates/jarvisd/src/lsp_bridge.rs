//! Real Language Server Protocol (JSON-RPC 2.0 over stdio) bridge with bounded timeouts
//! and automatic fallback to built-in `code_intel` probes when no server is installed.
//!
//! Supported servers (auto-detected on `PATH` or overridden in tests via env vars):
//! - `.rs` → `rust-analyzer` (when `Cargo.toml` exists or `JARVIS_LSP_RUST_BIN` is set)
//! - `.ts/.tsx/.js/.jsx/.mjs` → `typescript-language-server --stdio` (or `JARVIS_LSP_TS_BIN`)
//! - `.py` → `pyright-langserver --stdio` (or `JARVIS_LSP_PY_BIN`)

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct LspLocation {
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct LspDiagnosticItem {
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) severity: String,
    pub(crate) message: String,
    pub(crate) source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct LspHoverItem {
    pub(crate) signature: String,
    pub(crate) doc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct LspAppliedEdit {
    pub(crate) path: String,
    pub(crate) start_line: usize,
    pub(crate) start_column: usize,
    pub(crate) new_text: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ServerSpec {
    pub(crate) id: &'static str,
    pub(crate) binary: String,
    pub(crate) args: Vec<String>,
}

struct InboxState {
    responses: HashMap<u64, Value>,
    diagnostics: HashMap<String, Vec<LspDiagnosticItem>>,
    diag_seq: u64,
    closed: bool,
}

struct LspClient {
    child: Child,
    stdin: ChildStdin,
    next_id: u64,
    root: PathBuf,
    doc_versions: HashMap<PathBuf, i32>,
    inbox: Arc<(Mutex<InboxState>, Condvar)>,
}

impl Drop for LspClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) fn write_lsp_message(writer: &mut dyn Write, payload: &Value) -> io::Result<()> {
    let bytes =
        serde_json::to_vec(payload).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let header = format!("Content-Length: {}\r\n\r\n", bytes.len());
    writer.write_all(header.as_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

pub(crate) fn read_lsp_message(reader: &mut dyn BufRead) -> io::Result<Value> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "LSP stream closed",
            ));
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = val.trim().parse::<usize>().ok();
            }
        }
    }
    let len = content_length.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length header")
    })?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub(crate) fn path_to_file_uri(path: &Path) -> String {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = canon.to_string_lossy().replace('\\', "/");
    let mut encoded = String::from("file://");
    if !raw.starts_with('/') {
        encoded.push('/');
    }
    for byte in raw.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                encoded.push(*byte as char)
            }
            b => encoded.push_str(&format!("%{b:02X}")),
        }
    }
    encoded
}

pub(crate) fn file_uri_to_rel_path(uri: &str, root: &Path) -> Option<(PathBuf, String)> {
    let raw = uri.strip_prefix("file://")?;
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    decoded.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let decoded_str = String::from_utf8(decoded).ok()?;
    let pb = PathBuf::from(decoded_str);
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let canon_pb = fs::canonicalize(&pb).unwrap_or(pb);
    let rel = canon_pb.strip_prefix(&canon_root).ok()?;
    Some((canon_pb.clone(), rel.to_string_lossy().replace('\\', "/")))
}

fn binary_on_path(bin: &str) -> bool {
    if Path::new(bin).is_file() {
        return true;
    }
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(bin);
        candidate.is_file()
    })
}

fn timeout_from_env() -> Duration {
    let ms = env::var("JARVIS_LSP_TIMEOUT_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(2_500)
        .clamp(100, 15_000);
    Duration::from_millis(ms)
}

#[derive(Default, Clone)]
pub(crate) struct ServerOverrides {
    pub(crate) rust_bin: Option<String>,
    pub(crate) ts_bin: Option<String>,
    pub(crate) py_bin: Option<String>,
}

fn spec_for_file(root: &Path, rel_path: &str, overrides: &ServerOverrides) -> Option<ServerSpec> {
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "rs" => {
            let env_bin = overrides.rust_bin.clone().or_else(|| {
                env::var("JARVIS_LSP_RUST_BIN")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            if let Some(bin) = env_bin {
                if binary_on_path(&bin) {
                    return Some(ServerSpec {
                        id: "rust-analyzer",
                        binary: bin,
                        args: Vec::new(),
                    });
                }
                return None;
            }
            if root.join("Cargo.toml").is_file() && binary_on_path("rust-analyzer") {
                return Some(ServerSpec {
                    id: "rust-analyzer",
                    binary: "rust-analyzer".to_owned(),
                    args: Vec::new(),
                });
            }
            None
        }
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => {
            let env_bin = overrides.ts_bin.clone().or_else(|| {
                env::var("JARVIS_LSP_TS_BIN")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            if let Some(bin) = env_bin {
                if binary_on_path(&bin) {
                    return Some(ServerSpec {
                        id: "typescript-language-server",
                        binary: bin,
                        args: vec!["--stdio".to_owned()],
                    });
                }
                return None;
            }
            if (root.join("package.json").is_file() || root.join("tsconfig.json").is_file())
                && binary_on_path("typescript-language-server")
            {
                return Some(ServerSpec {
                    id: "typescript-language-server",
                    binary: "typescript-language-server".to_owned(),
                    args: vec!["--stdio".to_owned()],
                });
            }
            None
        }
        "py" => {
            let env_bin = overrides.py_bin.clone().or_else(|| {
                env::var("JARVIS_LSP_PY_BIN")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            if let Some(bin) = env_bin {
                if binary_on_path(&bin) {
                    return Some(ServerSpec {
                        id: "pyright",
                        binary: bin,
                        args: vec!["--stdio".to_owned()],
                    });
                }
                return None;
            }
            if (root.join("pyproject.toml").is_file()
                || root.join("setup.py").is_file()
                || root.join("requirements.txt").is_file())
                && binary_on_path("pyright-langserver")
            {
                return Some(ServerSpec {
                    id: "pyright",
                    binary: "pyright-langserver".to_owned(),
                    args: vec!["--stdio".to_owned()],
                });
            }
            None
        }
        _ => None,
    }
}

fn lang_id_for_rel(rel: &str) -> &'static str {
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "rs" => "rust",
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "py" => "python",
        "go" => "go",
        _ => "plaintext",
    }
}

impl LspClient {
    fn spawn(root: &Path, spec: &ServerSpec, timeout: Duration) -> Result<Self, String> {
        let mut cmd = Command::new(&spec.binary);
        cmd.args(&spec.args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn {}: {e}", spec.binary))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "LSP missing stdin pipe".to_owned())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "LSP missing stdout pipe".to_owned())?;

        let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let inbox = Arc::new((
            Mutex::new(InboxState {
                responses: HashMap::new(),
                diagnostics: HashMap::new(),
                diag_seq: 0,
                closed: false,
            }),
            Condvar::new(),
        ));

        let inbox_thread = Arc::clone(&inbox);
        let root_for_reader = canon_root.clone();
        let server_name = spec.id.to_owned();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let msg = match read_lsp_message(&mut reader) {
                    Ok(v) => v,
                    Err(_) => {
                        let (lock, cvar) = &*inbox_thread;
                        let mut guard = lock.lock().unwrap();
                        guard.closed = true;
                        cvar.notify_all();
                        break;
                    }
                };
                let (lock, cvar) = &*inbox_thread;
                let mut guard = lock.lock().unwrap();
                if let Some(method) = msg.get("method").and_then(Value::as_str) {
                    if method == "textDocument/publishDiagnostics" {
                        if let Some(params) = msg.get("params") {
                            if let Some(uri) = params.get("uri").and_then(Value::as_str) {
                                let rel = file_uri_to_rel_path(uri, &root_for_reader)
                                    .map(|(_, r)| r)
                                    .unwrap_or_else(|| uri.to_owned());
                                let items = parse_publish_diagnostics(&rel, &server_name, params);
                                guard.diagnostics.insert(uri.to_owned(), items);
                                guard.diag_seq = guard.diag_seq.saturating_add(1);
                                cvar.notify_all();
                            }
                        }
                    }
                } else if let Some(id) = msg.get("id").and_then(Value::as_u64) {
                    guard.responses.insert(id, msg);
                    cvar.notify_all();
                }
            }
        });

        let mut client = Self {
            child,
            stdin,
            next_id: 1,
            root: canon_root,
            doc_versions: HashMap::new(),
            inbox,
        };

        let root_uri = path_to_file_uri(&client.root);
        let init_params = json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "capabilities": {
                "textDocument": {
                    "synchronization": { "didSave": true },
                    "hover": { "contentFormat": ["markdown", "plaintext"] },
                    "definition": {},
                    "references": {},
                    "rename": {},
                    "publishDiagnostics": {}
                },
                "workspace": {
                    "applyEdit": true
                }
            }
        });
        let _init_resp = client.request("initialize", init_params, timeout)?;
        client.notify("initialized", json!({}))?;
        Ok(client)
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        write_lsp_message(&mut self.stdin, &payload)
            .map_err(|e| format!("LSP write `{method}` failed: {e}"))?;

        let deadline = Instant::now() + timeout;
        let (lock, cvar) = &*self.inbox;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(resp) = guard.responses.remove(&id) {
                if let Some(err) = resp.get("error") {
                    return Err(format!("LSP error on `{method}`: {err}"));
                }
                return Ok(resp.get("result").cloned().unwrap_or(Value::Null));
            }
            if guard.closed {
                return Err("LSP server closed connection".to_owned());
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(format!("LSP `{method}` timed out"));
            };
            let (next_guard, wait_res) = cvar.wait_timeout(guard, rem).unwrap();
            guard = next_guard;
            if wait_res.timed_out() && !guard.responses.contains_key(&id) {
                return Err(format!("LSP `{method}` timed out"));
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        write_lsp_message(&mut self.stdin, &payload)
            .map_err(|e| format!("LSP notify `{method}` failed: {e}"))
    }

    fn ensure_open(
        &mut self,
        abs_file: &Path,
        rel_path: &str,
        text: &str,
    ) -> Result<String, String> {
        let canon = fs::canonicalize(abs_file).unwrap_or_else(|_| abs_file.to_path_buf());
        let uri = path_to_file_uri(&canon);
        if let Some(ver) = self.doc_versions.get_mut(&canon) {
            *ver += 1;
            let version = *ver;
            self.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": [{ "text": text }]
                }),
            )?;
        } else {
            self.doc_versions.insert(canon, 1);
            self.notify(
                "textDocument/didOpen",
                json!({
                    "textDocument": {
                        "uri": uri,
                        "languageId": lang_id_for_rel(rel_path),
                        "version": 1,
                        "text": text
                    }
                }),
            )?;
        }
        Ok(uri)
    }

    fn diagnostics(
        &mut self,
        abs_file: &Path,
        rel_path: &str,
        text: &str,
        timeout: Duration,
    ) -> Result<Vec<LspDiagnosticItem>, String> {
        let before_seq = {
            let (lock, _) = &*self.inbox;
            lock.lock().unwrap().diag_seq
        };
        let uri = self.ensure_open(abs_file, rel_path, text)?;
        let wait_window = timeout.min(Duration::from_millis(350));
        let deadline = Instant::now() + wait_window;
        let (lock, cvar) = &*self.inbox;
        let mut guard = lock.lock().unwrap();
        while guard.diag_seq == before_seq && !guard.closed {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next_guard, wait_res) = cvar.wait_timeout(guard, rem).unwrap();
            guard = next_guard;
            if wait_res.timed_out() {
                break;
            }
        }
        Ok(guard.diagnostics.get(&uri).cloned().unwrap_or_default())
    }

    fn definition(
        &mut self,
        abs_file: &Path,
        rel_path: &str,
        text: &str,
        line_1: usize,
        col_1: usize,
        timeout: Duration,
    ) -> Result<Vec<LspLocation>, String> {
        let uri = self.ensure_open(abs_file, rel_path, text)?;
        let res = self.request(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri },
                "position": {
                    "line": line_1.saturating_sub(1),
                    "character": col_1.saturating_sub(1)
                }
            }),
            timeout,
        )?;
        Ok(parse_locations(&res, &self.root))
    }

    fn hover(
        &mut self,
        abs_file: &Path,
        rel_path: &str,
        text: &str,
        line_1: usize,
        col_1: usize,
        timeout: Duration,
    ) -> Result<Option<LspHoverItem>, String> {
        let uri = self.ensure_open(abs_file, rel_path, text)?;
        let res = self.request(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": uri },
                "position": {
                    "line": line_1.saturating_sub(1),
                    "character": col_1.saturating_sub(1)
                }
            }),
            timeout,
        )?;
        Ok(parse_hover(&res))
    }

    fn references(
        &mut self,
        abs_file: &Path,
        rel_path: &str,
        text: &str,
        line_1: usize,
        col_1: usize,
        timeout: Duration,
    ) -> Result<Vec<LspLocation>, String> {
        let uri = self.ensure_open(abs_file, rel_path, text)?;
        let res = self.request(
            "textDocument/references",
            json!({
                "textDocument": { "uri": uri },
                "position": {
                    "line": line_1.saturating_sub(1),
                    "character": col_1.saturating_sub(1)
                },
                "context": { "includeDeclaration": true }
            }),
            timeout,
        )?;
        Ok(parse_locations(&res, &self.root))
    }

    #[allow(clippy::too_many_arguments)]
    fn rename(
        &mut self,
        abs_file: &Path,
        rel_path: &str,
        text: &str,
        line_1: usize,
        col_1: usize,
        new_name: &str,
        apply: bool,
        timeout: Duration,
    ) -> Result<Vec<LspAppliedEdit>, String> {
        let uri = self.ensure_open(abs_file, rel_path, text)?;
        let res = self.request(
            "textDocument/rename",
            json!({
                "textDocument": { "uri": uri },
                "position": {
                    "line": line_1.saturating_sub(1),
                    "character": col_1.saturating_sub(1)
                },
                "newName": new_name
            }),
            timeout,
        )?;
        apply_workspace_edit(&res, &self.root, apply)
    }
}

fn parse_publish_diagnostics(
    rel_path: &str,
    server_name: &str,
    params: &Value,
) -> Vec<LspDiagnosticItem> {
    let mut out = Vec::new();
    let Some(arr) = params.get("diagnostics").and_then(Value::as_array) else {
        return out;
    };
    for d in arr.iter().take(40) {
        let line = d
            .pointer("/range/start/line")
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(0) + 1)
            .unwrap_or(1);
        let column = d
            .pointer("/range/start/character")
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(0) + 1)
            .unwrap_or(1);
        let severity = match d.get("severity").and_then(Value::as_u64) {
            Some(2) | Some(3) | Some(4) => "warning",
            _ => "error",
        };
        let message = d
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if !message.is_empty() {
            out.push(LspDiagnosticItem {
                path: rel_path.to_owned(),
                line,
                column,
                severity: severity.to_owned(),
                message,
                source: d
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or(server_name)
                    .to_owned(),
            });
        }
    }
    out
}

fn parse_locations(val: &Value, root: &Path) -> Vec<LspLocation> {
    let items: Vec<&Value> = match val {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![val],
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for item in items {
        let uri = item
            .get("targetUri")
            .or_else(|| item.get("uri"))
            .and_then(Value::as_str);
        let range = item
            .get("targetSelectionRange")
            .or_else(|| item.get("targetRange"))
            .or_else(|| item.get("range"));
        let Some(uri_str) = uri else {
            continue;
        };
        let Some((_, rel)) = file_uri_to_rel_path(uri_str, root) else {
            continue;
        };
        let line = range
            .and_then(|r| r.pointer("/start/line"))
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(0) + 1)
            .unwrap_or(1);
        let column = range
            .and_then(|r| r.pointer("/start/character"))
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(0) + 1)
            .unwrap_or(1);
        out.push(LspLocation {
            path: rel,
            line,
            column,
        });
    }
    out
}

fn extract_markup_text(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .map(extract_markup_text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => map
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        _ => String::new(),
    }
}

fn parse_hover(val: &Value) -> Option<LspHoverItem> {
    let contents = val.get("contents")?;
    let full = extract_markup_text(contents).trim().to_owned();
    if full.is_empty() {
        return None;
    }
    let mut lines = full
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("```"));
    let signature = lines.next().unwrap_or(&full).to_owned();
    let rest: Vec<&str> = lines.collect();
    let doc = (!rest.is_empty()).then(|| rest.join("\n"));
    Some(LspHoverItem { signature, doc })
}

#[derive(Clone)]
struct TextEditOp {
    start_line_0: usize,
    start_col_0: usize,
    end_line_0: usize,
    end_col_0: usize,
    new_text: String,
}

fn collect_text_edits_by_uri(val: &Value) -> HashMap<String, Vec<TextEditOp>> {
    let mut map: HashMap<String, Vec<TextEditOp>> = HashMap::new();
    let mut push_list = |uri: &str, edits: &[Value]| {
        let entry = map.entry(uri.to_owned()).or_default();
        for e in edits {
            let sl = e
                .pointer("/range/start/line")
                .and_then(Value::as_u64)
                .map(|n| usize::try_from(n).unwrap_or(0))
                .unwrap_or(0);
            let sc = e
                .pointer("/range/start/character")
                .and_then(Value::as_u64)
                .map(|n| usize::try_from(n).unwrap_or(0))
                .unwrap_or(0);
            let el = e
                .pointer("/range/end/line")
                .and_then(Value::as_u64)
                .map(|n| usize::try_from(n).unwrap_or(0))
                .unwrap_or(sl);
            let ec = e
                .pointer("/range/end/character")
                .and_then(Value::as_u64)
                .map(|n| usize::try_from(n).unwrap_or(0))
                .unwrap_or(sc);
            let new_text = e
                .get("newText")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            entry.push(TextEditOp {
                start_line_0: sl,
                start_col_0: sc,
                end_line_0: el,
                end_col_0: ec,
                new_text,
            });
        }
    };

    if let Some(changes) = val.get("changes").and_then(Value::as_object) {
        for (uri, list) in changes {
            if let Some(arr) = list.as_array() {
                push_list(uri, arr);
            }
        }
    }
    if let Some(doc_changes) = val.get("documentChanges").and_then(Value::as_array) {
        for item in doc_changes {
            if let (Some(uri), Some(edits)) = (
                item.pointer("/textDocument/uri").and_then(Value::as_str),
                item.get("edits").and_then(Value::as_array),
            ) {
                push_list(uri, edits);
            }
        }
    }
    map
}

fn line_col_to_byte_offset(text: &str, line_0: usize, col_0: usize) -> usize {
    let mut cur_line = 0usize;
    let mut line_start = 0usize;
    for (idx, ch) in text.char_indices() {
        if cur_line == line_0 {
            line_start = idx;
            break;
        }
        if ch == '\n' {
            cur_line += 1;
            line_start = idx + 1;
        }
    }
    if cur_line < line_0 {
        return text.len();
    }
    let slice = &text[line_start..];
    let mut utf16_or_chars = 0usize;
    for (rel_idx, ch) in slice.char_indices() {
        if ch == '\n' || ch == '\r' || utf16_or_chars >= col_0 {
            return line_start + rel_idx;
        }
        utf16_or_chars += ch.len_utf16();
    }
    text.len()
}

fn apply_workspace_edit(
    val: &Value,
    root: &Path,
    apply: bool,
) -> Result<Vec<LspAppliedEdit>, String> {
    let by_uri = collect_text_edits_by_uri(val);
    let mut applied = Vec::new();
    for (uri, mut ops) in by_uri {
        let Some((abs, rel)) = file_uri_to_rel_path(&uri, root) else {
            continue;
        };
        let mut content = fs::read_to_string(&abs)
            .map_err(|e| format!("failed to read `{rel}` for rename: {e}"))?;
        // Sort reverse document order so byte offsets remain valid across edits
        ops.sort_by(|a, b| {
            b.start_line_0
                .cmp(&a.start_line_0)
                .then_with(|| b.start_col_0.cmp(&a.start_col_0))
        });
        for op in &ops {
            let start = line_col_to_byte_offset(&content, op.start_line_0, op.start_col_0);
            let end = line_col_to_byte_offset(&content, op.end_line_0, op.end_col_0);
            if start <= end && end <= content.len() {
                content.replace_range(start..end, &op.new_text);
                applied.push(LspAppliedEdit {
                    path: rel.clone(),
                    start_line: op.start_line_0 + 1,
                    start_column: op.start_col_0 + 1,
                    new_text: op.new_text.clone(),
                });
            }
        }
        if apply && !ops.is_empty() {
            fs::write(&abs, content.as_bytes())
                .map_err(|e| format!("failed to write `{rel}` during rename: {e}"))?;
        }
    }
    Ok(applied)
}

pub(crate) struct LspBridge {
    sessions: Mutex<HashMap<(PathBuf, &'static str), LspClient>>,
    timeout: Duration,
    overrides: ServerOverrides,
}

impl LspBridge {
    pub(crate) fn shared() -> &'static Self {
        static GLOBAL: OnceLock<LspBridge> = OnceLock::new();
        GLOBAL.get_or_init(|| Self {
            sessions: Mutex::new(HashMap::new()),
            timeout: timeout_from_env(),
            overrides: ServerOverrides::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_test_config(timeout: Duration, overrides: ServerOverrides) -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            timeout,
            overrides,
        }
    }

    fn effective_timeout(&self) -> Duration {
        #[cfg(test)]
        {
            self.timeout
        }
        #[cfg(not(test))]
        {
            let _ = self.timeout;
            timeout_from_env()
        }
    }

    fn with_client<T, F>(&self, root: &Path, rel_path: &str, f: F) -> Option<(&'static str, T)>
    where
        F: FnOnce(&mut LspClient, Duration) -> Result<T, String>,
    {
        let spec = spec_for_file(root, rel_path, &self.overrides)?;
        let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let key = (canon_root.clone(), spec.id);
        let timeout = self.effective_timeout();

        let mut sessions = self.sessions.lock().unwrap();
        if let Some(existing) = sessions.get_mut(&key) {
            let dead = {
                let (lock, _) = &*existing.inbox;
                lock.lock().unwrap().closed
            };
            if dead {
                sessions.remove(&key);
            }
        }
        if !sessions.contains_key(&key) {
            let client = LspClient::spawn(&canon_root, &spec, timeout).ok()?;
            sessions.insert(key.clone(), client);
        }

        let client = sessions.get_mut(&key)?;
        match f(client, timeout) {
            Ok(res) => Some((spec.id, res)),
            Err(_) => {
                sessions.remove(&key);
                None
            }
        }
    }

    pub(crate) fn diagnostics(
        &self,
        root: &Path,
        rel_path: &str,
        content: &str,
    ) -> Option<(&'static str, Vec<LspDiagnosticItem>)> {
        let abs = root.join(rel_path);
        self.with_client(root, rel_path, |c, timeout| {
            c.diagnostics(&abs, rel_path, content, timeout)
        })
    }

    pub(crate) fn definition(
        &self,
        root: &Path,
        rel_path: &str,
        content: &str,
        line_1: usize,
        col_1: usize,
    ) -> Option<(&'static str, Vec<LspLocation>)> {
        let abs = root.join(rel_path);
        let (server, locs) = self.with_client(root, rel_path, |c, timeout| {
            c.definition(&abs, rel_path, content, line_1, col_1, timeout)
        })?;
        (!locs.is_empty()).then_some((server, locs))
    }

    pub(crate) fn hover(
        &self,
        root: &Path,
        rel_path: &str,
        content: &str,
        line_1: usize,
        col_1: usize,
    ) -> Option<(&'static str, LspHoverItem)> {
        let abs = root.join(rel_path);
        let (server, item) = self.with_client(root, rel_path, |c, timeout| {
            c.hover(&abs, rel_path, content, line_1, col_1, timeout)
        })?;
        item.map(|h| (server, h))
    }

    pub(crate) fn references(
        &self,
        root: &Path,
        rel_path: &str,
        content: &str,
        line_1: usize,
        col_1: usize,
    ) -> Option<(&'static str, Vec<LspLocation>)> {
        let abs = root.join(rel_path);
        let (server, locs) = self.with_client(root, rel_path, |c, timeout| {
            c.references(&abs, rel_path, content, line_1, col_1, timeout)
        })?;
        (!locs.is_empty()).then_some((server, locs))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rename(
        &self,
        root: &Path,
        rel_path: &str,
        content: &str,
        line_1: usize,
        col_1: usize,
        new_name: &str,
        apply: bool,
    ) -> Option<(&'static str, Vec<LspAppliedEdit>)> {
        let abs = root.join(rel_path);
        let (server, edits) = self.with_client(root, rel_path, |c, timeout| {
            c.rename(
                &abs, rel_path, content, line_1, col_1, new_name, apply, timeout,
            )
        })?;
        (!edits.is_empty()).then_some((server, edits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn lsp_framing_roundtrips_multibyte_utf8_content_length() {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "result": {
                "contents": "π — Unicode greeting 👋"
            }
        });
        let mut wire = Vec::new();
        write_lsp_message(&mut wire, &msg).unwrap();
        let text = String::from_utf8(wire.clone()).unwrap();
        let body = serde_json::to_vec(&msg).unwrap();
        assert!(text.starts_with(&format!("Content-Length: {}\r\n\r\n", body.len())));
        let mut cursor = BufReader::new(Cursor::new(wire));
        let decoded = read_lsp_message(&mut cursor).unwrap();
        assert_eq!(decoded, msg);
    }

    #[test]
    fn lsp_bridge_talks_jsonrpc_to_fake_stdio_server_for_all_five_methods() {
        let base = std::env::temp_dir().join(format!(
            "jarvis-lsp-bridge-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let root = base.join("repo");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname=\"demo\"\nversion=\"0.1.0\"\n",
        )
        .unwrap();
        let main_rs = root.join("src/main.rs");
        fs::write(&main_rs, "fn alpha() {}\nfn main() { alpha(); }\n").unwrap();

        let fake_server = base.join("fake_lsp.py");
        let main_uri = path_to_file_uri(&main_rs);
        let script = r#"#!/usr/bin/env python3
# FAKE LSP STDIO SERVER (TEST FIXTURE)
import json, sys

def read_msg():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        s = line.decode("utf-8").rstrip("\r\n")
        if s == "":
            break
        if ":" in s:
            k, v = s.split(":", 1)
            headers[k.strip().lower()] = v.strip()
    n = int(headers["content-length"])
    payload = sys.stdin.buffer.read(n)
    return json.loads(payload.decode("utf-8"))

def send_msg(obj):
    data = json.dumps(obj).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {len(data)}\r\n\r\n".encode("ascii") + data)
    sys.stdout.buffer.flush()

last_uri = None
while True:
    msg = read_msg()
    if msg is None:
        break
    method = msg.get("method")
    mid = msg.get("id")
    if method == "initialize":
        send_msg({"jsonrpc": "2.0", "id": mid, "result": {"capabilities": {"hoverProvider": True}}})
    elif method == "textDocument/didOpen":
        uri = msg["params"]["textDocument"]["uri"]
        last_uri = uri
        send_msg({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": [{
                    "range": {"start": {"line": 1, "character": 12}, "end": {"line": 1, "character": 17}},
                    "severity": 2,
                    "source": "fake-lsp",
                    "message": "fake warning on alpha"
                }]
            }
        })
    elif method == "textDocument/definition":
        send_msg({
            "jsonrpc": "2.0",
            "id": mid,
            "result": [{"uri": last_uri, "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 8}}}]
        })
    elif method == "textDocument/hover":
        send_msg({
            "jsonrpc": "2.0",
            "id": mid,
            "result": {"contents": {"kind": "markdown", "value": "fn alpha()\nFake LSP hover doc"}}
        })
    elif method == "textDocument/references":
        send_msg({
            "jsonrpc": "2.0",
            "id": mid,
            "result": [
                {"uri": last_uri, "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 8}}},
                {"uri": last_uri, "range": {"start": {"line": 1, "character": 12}, "end": {"line": 1, "character": 17}}}
            ]
        })
    elif method == "textDocument/rename":
        new_name = msg["params"]["newName"]
        send_msg({
            "jsonrpc": "2.0",
            "id": mid,
            "result": {
                "changes": {
                    last_uri: [
                        {"range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 8}}, "newText": new_name},
                        {"range": {"start": {"line": 1, "character": 12}, "end": {"line": 1, "character": 17}}, "newText": new_name}
                    ]
                }
            }
        })
"#;
        fs::write(&fake_server, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&fake_server).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&fake_server, perms).unwrap();
        }

        let bridge = LspBridge::with_test_config(
            Duration::from_secs(3),
            ServerOverrides {
                rust_bin: Some(fake_server.display().to_string()),
                ..ServerOverrides::default()
            },
        );
        let content = fs::read_to_string(&main_rs).unwrap();
        assert!(!main_uri.is_empty());

        let (srv, diags) = bridge
            .diagnostics(&root, "src/main.rs", &content)
            .expect("diagnostics");
        assert_eq!(srv, "rust-analyzer");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].line, 2);
        assert_eq!(diags[0].column, 13);
        assert_eq!(diags[0].severity, "warning");
        assert!(diags[0].message.contains("fake warning"));

        let (_, defs) = bridge
            .definition(&root, "src/main.rs", &content, 2, 13)
            .expect("definition");
        assert_eq!(defs.len(), 1);
        assert_eq!(
            (defs[0].path.as_str(), defs[0].line, defs[0].column),
            ("src/main.rs", 1, 4)
        );

        let (_, hover) = bridge
            .hover(&root, "src/main.rs", &content, 2, 13)
            .expect("hover");
        assert_eq!(hover.signature, "fn alpha()");
        assert_eq!(hover.doc.as_deref(), Some("Fake LSP hover doc"));

        let (_, refs) = bridge
            .references(&root, "src/main.rs", &content, 2, 13)
            .expect("references");
        assert_eq!(refs.len(), 2);

        let (_, edits) = bridge
            .rename(&root, "src/main.rs", &content, 2, 13, "beta", true)
            .expect("rename");
        assert_eq!(edits.len(), 2);
        let updated = fs::read_to_string(&main_rs).unwrap();
        assert_eq!(updated, "fn beta() {}\nfn main() { beta(); }\n");

        drop(bridge);
        let _ = fs::remove_dir_all(&base);
    }
}
