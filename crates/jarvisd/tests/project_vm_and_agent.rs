//! End-to-end integration tests for:
//! 1. Per-project isolated VM/sandbox (`/v1/vms`, `/v1/projects/{p}/vm/*`) — start, isolated exec
//!    with cleared secrets, egress SSRF blocking, snapshots + restore, interactive VM PTY shell, stop.
//! 2. Code Intelligence (`/v1/code/search`, `/replace`, `/symbols`, `/lsp/*`, `/complete`).
//! 3. Autonomous Multi-Step Streaming Agent Loop (`/v1/code/threads/{id}/agent-run` over SSE)
//!    invoking real workspace tools + VM-isolated `run_command` and persisting `tool_calls`.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

struct MockAgentLlm {
    port: u16,
}

impl MockAgentLlm {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let step = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = [0u8; 32768];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let reply = if req.contains("Insert at <CURSOR>:") {
                    "a.saturating_mul(b)"
                } else {
                    let turn = step.fetch_add(1, Ordering::SeqCst);
                    if turn == 0 {
                        "Inspecting math implementation first.\n<tool_call>{\"name\":\"search_code\",\"arguments\":{\"query\":\"compute_tax\"}}</tool_call>\n<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"src/lib.rs\"}}</tool_call>"
                    } else if turn == 1 {
                        "Updating src/lib.rs and verifying inside isolated project VM.\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"src/lib.rs\",\"summary\":\"Use saturating_mul\",\"content\":\"pub fn compute_tax(amount: i64, rate: i64) -> i64 {\\n    amount.saturating_mul(rate) / 100\\n}\\n\"}}</tool_call>\n<tool_call>{\"name\":\"run_command\",\"arguments\":{\"command\":\"echo VM_AGENT_CHECK && cat src/lib.rs\"}}</tool_call>"
                    } else {
                        "All verified inside the isolated project VM. `compute_tax` now uses `saturating_mul`."
                    }
                };

                let body = json!({
                    "id": "chatcmpl-agent-e2e",
                    "choices": [{
                        "message": { "role": "assistant", "content": reply }
                    }],
                    "usage": { "prompt_tokens": 50, "completion_tokens": 35 }
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        Self { port }
    }
}

struct ScriptedMockLlm {
    port: u16,
}

impl ScriptedMockLlm {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(usize, &str) -> String + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let step = Arc::new(AtomicUsize::new(0));
        let handler = Arc::new(handler);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let req = read_http_request(&mut stream);
                if req.starts_with("GET /v1/models") {
                    let body = json!({ "data": [{ "id": "gpt-5.4" }] }).to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }
                let turn = step.fetch_add(1, Ordering::SeqCst);
                let reply = handler(turn, &req);
                if req.contains("\"stream\":true") {
                    let mid = reply.len() / 2;
                    let split = reply
                        .char_indices()
                        .map(|(i, _)| i)
                        .find(|&i| i >= mid)
                        .unwrap_or(reply.len());
                    let (p1, p2) = reply.split_at(split);
                    let mut sse = String::from(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                    );
                    let c1 = json!({
                        "id": "chatcmpl-scripted",
                        "object": "chat.completion.chunk",
                        "choices": [{
                            "index": 0,
                            "delta": { "role": "assistant", "content": p1 }
                        }]
                    });
                    sse.push_str(&format!("data: {c1}\n\n"));
                    if !p2.is_empty() {
                        let c2 = json!({
                            "id": "chatcmpl-scripted",
                            "object": "chat.completion.chunk",
                            "choices": [{
                                "index": 0,
                                "delta": { "content": p2 }
                            }]
                        });
                        sse.push_str(&format!("data: {c2}\n\n"));
                    }
                    let c_usage = json!({
                        "id": "chatcmpl-scripted",
                        "object": "chat.completion.chunk",
                        "choices": [{
                            "index": 0,
                            "delta": {},
                            "finish_reason": "stop"
                        }],
                        "usage": { "prompt_tokens": 42, "completion_tokens": 24, "total_tokens": 66 }
                    });
                    sse.push_str(&format!("data: {c_usage}\n\ndata: [DONE]\n\n"));
                    let _ = stream.write_all(sse.as_bytes());
                } else {
                    let body = json!({
                        "id": "chatcmpl-scripted",
                        "choices": [{
                            "message": { "role": "assistant", "content": reply }
                        }],
                        "usage": { "prompt_tokens": 42, "completion_tokens": 24, "total_tokens": 66 }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });
        Self { port }
    }
}

fn read_http_request(stream: &mut TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    let mut content_len: usize = 0;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
                head.push_str(&line);
                if line == "\r\n" || line == "\n" {
                    break;
                }
            }
        }
    }
    if content_len > 0 {
        let mut body = vec![0u8; content_len];
        if reader.read_exact(&mut body).is_ok() {
            head.push_str(&String::from_utf8_lossy(&body));
        }
    }
    head
}

struct Daemon {
    child: Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path, workspace: &Path) -> Self {
        Self::spawn_with_env(data, workspace, &[])
    }

    fn spawn_with_env(data: &Path, workspace: &Path, extra_env: &[(&str, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_WORKSPACE_ROOT", workspace)
            .env("TOP_SECRET_HOST_KEY", "should-never-enter-vm")
            .envs(extra_env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if http_raw(port, "GET", "/v1/health", None).is_ok() {
                return daemon;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("jarvisd did not become healthy");
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http_raw(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let payload = body.unwrap_or("");
    let req = if body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
    };
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;
    let (head, body_raw) = raw
        .split_once("\r\n\r\n")
        .ok_or("malformed http response")?;
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or("missing status")?;
    let decoded = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body_raw)
    } else {
        body_raw.to_string()
    };
    Ok((status, decoded))
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((size_hex, after)) = rest.split_once("\r\n") {
        let Ok(size) = usize::from_str_radix(size_hex.trim(), 16) else {
            break;
        };
        if size == 0 {
            break;
        }
        if after.len() < size {
            out.push_str(after);
            break;
        }
        out.push_str(&after[..size]);
        rest = after[size..].strip_prefix("\r\n").unwrap_or(&after[size..]);
    }
    out
}

fn http_json(port: u16, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let text = body.map(|v| v.to_string());
    let (status, raw) = http_raw(port, method, path, text.as_deref()).expect("http request");
    let val: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("invalid json ({status}): {e}\n{raw}"));
    (status, val)
}

fn temp_workspace(label: &str) -> (PathBuf, PathBuf, PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("jarvis-vm-agent-{label}-{nanos}"));
    let data = base.join("data");
    let repo = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/lib.rs"),
        "/// Calculates sales tax.\npub fn compute_tax(amount: i64, rate: i64) -> i64 {\n    (amount * rate) / 100\n}\n",
    )
    .unwrap();
    fs::write(repo.join("broken.json"), "{ \"unclosed\": true ").unwrap();
    let _ = Command::new("git")
        .current_dir(&repo)
        .args(["init", "-b", "main"])
        .output();
    let _ = Command::new("git")
        .current_dir(&repo)
        .args(["config", "user.email", "test@jarvis.local"])
        .output();
    let _ = Command::new("git")
        .current_dir(&repo)
        .args(["config", "user.name", "Jarvis Test"])
        .output();
    let _ = Command::new("git")
        .current_dir(&repo)
        .args(["add", "."])
        .output();
    let _ = Command::new("git")
        .current_dir(&repo)
        .args(["commit", "-m", "init"])
        .output();
    (base, data, repo)
}

#[test]
fn per_project_vm_code_intel_and_autonomous_streaming_agent_work_end_to_end() {
    let (base, data, repo) = temp_workspace("e2e");
    let llm = MockAgentLlm::start();
    let daemon = Daemon::spawn(&data, &repo);
    let port = daemon.port;

    // 1. Register local mock LLM provider
    let (st, _) = http_json(
        port,
        "POST",
        "/v1/llm/providers",
        Some(json!({
            "id": "agent-llm",
            "name": "Agent LLM",
            "protocol": "openai_compatible",
            "base_url": format!("http://127.0.0.1:{}/v1", llm.port),
            "default_model": "gpt-5.4",
            "auth_mode": "none",
            "is_default": true
        })),
    );
    assert_eq!(st, 200);

    // 2. Per-Project VM: probe -> start -> isolated exec (no host secrets) -> egress SSRF -> snapshot/restore -> VM PTY -> stop
    let (st, vms) = http_json(port, "GET", "/v1/vms", None);
    assert_eq!(st, 200);
    assert!(vms["recommended_backend"].is_string(), "vms={vms}");

    let (st, started) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/start",
        Some(json!({ "egress_mode": "offline", "memory_mb": 1024, "cpus": 2 })),
    );
    assert_eq!(st, 200, "start={started}");
    assert_eq!(started["vm"]["state"], "running");
    assert_eq!(started["vm"]["secrets_isolated"], true);

    let (st, exec_out) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/exec",
        Some(json!({ "command": "echo SANDBOX_HELLO && env" })),
    );
    assert_eq!(st, 200, "exec={exec_out}");
    assert_eq!(exec_out["exit_code"], 0);
    assert_eq!(exec_out["isolated"], true);
    let stdout = exec_out["stdout"].as_str().unwrap_or("");
    assert!(stdout.contains("SANDBOX_HELLO"));
    assert!(stdout.contains("JARVIS_VM=1"));
    assert!(
        !stdout.contains("TOP_SECRET_HOST_KEY") && !stdout.contains("should-never-enter-vm"),
        "host secret leaked into VM: {stdout}"
    );

    let (st, egress_meta) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/egress-check",
        Some(json!({ "url": "http://169.254.169.254/latest/meta-data" })),
    );
    assert_eq!(st, 200);
    assert_eq!(egress_meta["allowed"], false);

    let (st, snap) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/snapshot",
        Some(json!({ "label": "before-test" })),
    );
    assert_eq!(st, 201, "snap={snap}");
    let snap_id = snap["snapshot"]["id"].as_str().unwrap().to_string();

    let (st, _) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/exec",
        Some(json!({ "command": "echo dirty > temp_marker.txt" })),
    );
    assert_eq!(st, 200);
    assert!(repo.join("temp_marker.txt").exists());

    let (st, restored) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/restore",
        Some(json!({ "snapshot_id": snap_id })),
    );
    assert_eq!(st, 200, "restore={restored}");
    assert!(!repo.join("temp_marker.txt").exists());

    let (st, vm_term) = http_json(
        port,
        "POST",
        "/v1/projects/alpha/vm/terminal",
        Some(json!({})),
    );
    assert_eq!(st, 201, "vm_term={vm_term}");
    assert!(vm_term["terminal_id"].is_string());

    // 3. Code Intelligence: search, symbols, definition, hover, diagnostics, ghost-text complete
    let (st, search) = http_json(
        port,
        "GET",
        "/v1/code/search?project=alpha&q=compute_tax",
        None,
    );
    assert_eq!(st, 200, "search={search}");
    assert!(search["total_hits"].as_u64().unwrap_or(0) >= 1);

    let (st, syms) = http_json(
        port,
        "GET",
        "/v1/code/symbols?project=alpha&q=compute",
        None,
    );
    assert_eq!(st, 200, "syms={syms}");
    assert_eq!(syms["symbols"][0]["name"], "compute_tax");

    let (st, def) = http_json(
        port,
        "POST",
        "/v1/code/lsp/definition",
        Some(json!({ "project": "alpha", "symbol": "compute_tax" })),
    );
    assert_eq!(st, 200);
    assert_eq!(def["definitions"][0]["path"], "src/lib.rs");

    let (st, hover) = http_json(
        port,
        "POST",
        "/v1/code/lsp/hover",
        Some(json!({ "project": "alpha", "symbol": "compute_tax" })),
    );
    assert_eq!(st, 200);
    assert!(hover["hover"]["doc"]
        .as_str()
        .unwrap_or("")
        .contains("Calculates sales tax"));

    let (st, diags) = http_json(
        port,
        "POST",
        "/v1/code/lsp/diagnostics",
        Some(json!({ "project": "alpha", "path": "broken.json" })),
    );
    assert_eq!(st, 200);
    assert!(!diags["diagnostics"].as_array().unwrap().is_empty());

    let (st, complete) = http_json(
        port,
        "POST",
        "/v1/code/complete",
        Some(json!({
            "project": "alpha",
            "path": "src/lib.rs",
            "language": "rust",
            "prefix": "pub fn f(a: i64, b: i64) -> i64 {\n    ",
            "suffix": "\n}"
        })),
    );
    assert_eq!(st, 200, "complete={complete}");
    assert!(complete["completion"]
        .as_str()
        .unwrap_or("")
        .contains("saturating_mul"));

    // 4. Autonomous Multi-Step Streaming Agent Loop (SSE) executing tools + VM command!
    let (st, created) = http_json(
        port,
        "POST",
        "/v1/code/threads",
        Some(json!({
            "project": "alpha",
            "title": "Harden tax math",
            "workspace_mode": "local",
            "permission_mode": "auto_edit"
        })),
    );
    assert_eq!(st, 201, "create thread={created}");
    let tid = created["id"]
        .as_str()
        .or_else(|| created["thread"]["id"].as_str())
        .unwrap_or_else(|| panic!("missing thread id in {created}"))
        .to_string();

    let agent_body = json!({
        "project": "alpha",
        "prompt": "Find compute_tax, harden overflow math, and verify inside the project VM",
        "permission_mode": "auto_edit",
        "max_steps": 5
    })
    .to_string();
    let (st, sse_raw) = http_raw(
        port,
        "POST",
        &format!("/v1/code/threads/{tid}/agent-run"),
        Some(&agent_body),
    )
    .expect("sse agent run");
    assert_eq!(st, 200, "sse={sse_raw}");
    assert!(
        sse_raw.contains("event: status"),
        "missing status SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("event: tool_start"),
        "missing tool_start SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("event: tool_result"),
        "missing tool_result SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("VM_AGENT_CHECK"),
        "missing VM command output:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("event: edit"),
        "missing edit SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("event: tool_output"),
        "missing tool_output SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("diff_preview"),
        "missing diff_preview in SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("event: delta"),
        "missing delta SSE:\n{sse_raw}"
    );
    assert!(
        sse_raw.contains("event: done"),
        "missing done SSE:\n{sse_raw}"
    );

    // Verify file on disk was actually hardened by the agent loop and tool_calls persisted in thread log!
    let updated_src = fs::read_to_string(repo.join("src/lib.rs")).unwrap();
    assert!(updated_src.contains("saturating_mul"), "disk={updated_src}");

    let (st, threads) = http_json(port, "GET", "/v1/code/threads?project=alpha", None);
    assert_eq!(st, 200);
    let turns = threads["threads"][0]["messages"].as_array().unwrap();
    let assistant = turns.last().unwrap();
    let tool_calls = assistant["tool_calls"].as_array().unwrap();
    assert!(
        tool_calls.len() >= 4,
        "expected 4 persisted tool calls, got: {tool_calls:?}"
    );
    assert!(
        tool_calls
            .iter()
            .any(|tc| tc["tool"] == "run_command" && tc["vm_isolated"] == true),
        "run_command must be marked vm_isolated=true: {tool_calls:?}"
    );

    let (st, stopped) = http_json(port, "POST", "/v1/projects/alpha/vm/stop", None);
    assert_eq!(st, 200);
    assert_eq!(stopped["vm"]["state"], "stopped");

    let _ = fs::remove_dir_all(&base);
}

fn http_ndjson(port: u16, path: &str, ndjson: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ndjson}",
        ndjson.len()
    );
    stream.write_all(req.as_bytes()).expect("write ndjson");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read ndjson");
    let (head, body_raw) = raw.split_once("\r\n\r\n").expect("malformed http response");
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .expect("missing status");
    let decoded = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body_raw)
    } else {
        body_raw.to_string()
    };
    let val = serde_json::from_str(&decoded)
        .unwrap_or_else(|e| panic!("invalid json ({status}): {e}\n{decoded}"));
    (status, val)
}

fn board_card_ids(port: u16, project: &str, lane: &str) -> Vec<String> {
    let (st, board) = http_json(port, "GET", &format!("/v1/projects/{project}/board"), None);
    assert_eq!(st, 200, "board={board}");
    board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find(|item| item["lane"] == lane)
        .and_then(|item| item["cards"].as_array())
        .map(|cards| {
            cards
                .iter()
                .filter_map(|card| card["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn register_llm(port: u16, llm_port: u16) {
    let (st, res) = http_json(
        port,
        "POST",
        "/v1/llm/providers",
        Some(json!({
            "id": "agent-llm",
            "name": "Agent LLM",
            "protocol": "openai_compatible",
            "base_url": format!("http://127.0.0.1:{llm_port}/v1"),
            "default_model": "gpt-5.4",
            "auth_mode": "none",
            "is_default": true
        })),
    );
    assert_eq!(st, 200, "register_llm={res}");
}

fn post_sse_stream<F>(port: u16, path: &str, body: Value, mut on_event: F)
where
    F: FnMut(&str, &Value),
{
    let payload = body.to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect sse");
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(req.as_bytes()).expect("write sse req");

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).expect("read status");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("bad status line: {status_line}"));
    let mut chunked = false;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).expect("read header");
        if h == "\r\n" || h == "\n" || h.is_empty() {
            break;
        }
        if h.to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
        {
            chunked = true;
        }
    }
    assert_eq!(status, 200, "unexpected SSE HTTP status {status}");

    let mut buf: Vec<u8> = Vec::new();
    let mut eof = false;
    let mut event_name = String::from("message");
    let mut data_lines: Vec<String> = Vec::new();

    loop {
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string();
            if line.is_empty() {
                if !data_lines.is_empty() {
                    let joined = data_lines.join("\n");
                    let parsed: Value =
                        serde_json::from_str(&joined).unwrap_or_else(|_| json!({ "raw": joined }));
                    on_event(&event_name, &parsed);
                    event_name = String::from("message");
                    data_lines.clear();
                }
            } else if let Some(ev) = line.strip_prefix("event:") {
                event_name = ev.trim().to_string();
            } else if let Some(d) = line.strip_prefix("data:") {
                data_lines.push(d.strip_prefix(' ').unwrap_or(d).to_string());
            }
        }
        if eof {
            if !data_lines.is_empty() {
                let joined = data_lines.join("\n");
                let parsed: Value =
                    serde_json::from_str(&joined).unwrap_or_else(|_| json!({ "raw": joined }));
                on_event(&event_name, &parsed);
            }
            break;
        }
        if chunked {
            let mut size_line = String::new();
            let n = reader.read_line(&mut size_line).expect("read chunk size");
            if n == 0 {
                eof = true;
                continue;
            }
            let hex = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16)
                .unwrap_or_else(|e| panic!("bad chunk size `{size_line}`: {e}"));
            if size == 0 {
                let mut end = String::new();
                let _ = reader.read_line(&mut end);
                eof = true;
                continue;
            }
            let mut chunk = vec![0u8; size];
            reader.read_exact(&mut chunk).expect("read chunk payload");
            let mut crlf = [0u8; 2];
            let _ = io::Read::read_exact(&mut reader, &mut crlf);
            buf.extend_from_slice(&chunk);
        } else {
            let mut tmp = [0u8; 4096];
            let n = io::Read::read(&mut reader, &mut tmp).expect("read sse bytes");
            if n == 0 {
                eof = true;
            } else {
                buf.extend_from_slice(&tmp[..n]);
            }
        }
    }
}

#[test]
fn ask_mode_approval_approve_edit_reject_and_board_events() {
    let (base, data, repo) = temp_workspace("ask-mode");
    let llm = ScriptedMockLlm::start(|turn, _req| {
        match turn {
        0 => "Running verification command first.\n<tool_call>{\"name\":\"run_command\",\"arguments\":{\"command\":\"echo ORIG_CMD\"}}</tool_call>".to_string(),
        1 => "Applying safe edit and proposing optional file.\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"src/lib.rs\",\"summary\":\"Use saturating_mul\",\"content\":\"pub fn compute_tax(amount: i64, rate: i64) -> i64 {\\n    amount.saturating_mul(rate) / 100\\n}\\n\"}}</tool_call>\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"src/rejected.rs\",\"summary\":\"Rejected module\",\"content\":\"pub fn blocked() {}\\n\"}}</tool_call>".to_string(),
        _ => "Ask-mode verification finished.".to_string(),
    }
    });
    let daemon = Daemon::spawn(&data, &repo);
    let port = daemon.port;
    register_llm(port, llm.port);

    let ndjson = [
        json!({"id":"ask-e1","seq":1,"ts_ms":1000,"org_id":"amaris","project_id":"alpha","card_id":"card-ask-1","kind":{"type":"idea_captured","title":"Ask mode board sync"}}).to_string(),
        json!({"id":"ask-e2","seq":2,"ts_ms":1001,"org_id":"amaris","project_id":"alpha","card_id":"card-ask-1","kind":{"type":"spec_approved","spec_ref":"specs/ask.md","size":"s"}}).to_string(),
        json!({"id":"ask-e3","seq":3,"ts_ms":1002,"org_id":"amaris","project_id":"alpha","card_id":"card-ask-1","kind":{"type":"task_ready"}}).to_string(),
        json!({"id":"ask-e4","seq":4,"ts_ms":1003,"org_id":"amaris","project_id":"alpha","card_id":"card-ask-1","kind":{"type":"agent_started","family":"open_ai","workspace":{"kind":"worktree","path":"/tmp/ask"},"branch":"jarvis/ask"}}).to_string(),
    ]
    .join("\n");
    let (st, imp) = http_ndjson(port, "/v1/projects/alpha/import", &ndjson);
    assert_eq!(st, 200, "import={imp}");
    assert!(
        board_card_ids(port, "alpha", "working").contains(&"card-ask-1".to_string()),
        "card-ask-1 must start in working lane"
    );

    let (st, created) = http_json(
        port,
        "POST",
        "/v1/code/threads",
        Some(json!({
            "project": "alpha",
            "title": "Ask approval flow",
            "card_id": "card-ask-1",
            "workspace_mode": "local",
            "permission_mode": "ask"
        })),
    );
    assert_eq!(st, 201, "create={created}");
    let tid = created["id"].as_str().unwrap().to_string();

    let mut saw_needs_you = false;
    let mut saw_resumed_working = false;
    let mut saw_diff_preview = false;
    let mut saw_edited_output = false;
    let mut saw_orig_output = false;
    let mut saw_done = false;
    let mut resolved_decisions = Vec::new();

    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid}/agent-run"),
        json!({
            "project": "alpha",
            "prompt": "Verify with command and propose edits",
            "mode": "ask",
            "max_steps": 5
        }),
        |evt, data| match evt {
            "tool_output" => {
                let line = data["line"].as_str().unwrap_or("");
                if line.contains("EDITED_ASK_OK") {
                    saw_edited_output = true;
                }
                if line.contains("ORIG_CMD") {
                    saw_orig_output = true;
                }
            }
            "approval_required" => {
                let run_id = data["run_id"].as_str().expect("run_id");
                let approval_id = data["approval_id"].as_str().expect("approval_id");
                let tool = data["tool"].as_str().unwrap_or("");
                if board_card_ids(port, "alpha", "needs_you").contains(&"card-ask-1".to_string()) {
                    saw_needs_you = true;
                }
                if tool == "run_command" {
                    let (dst, dbody) = http_json(
                        port,
                        "POST",
                        &format!("/v1/code/threads/{tid}/agent-run/{run_id}/decision"),
                        Some(json!({
                            "approval_id": approval_id,
                            "decision": "edit",
                            "command": "echo EDITED_ASK_OK"
                        })),
                    );
                    assert_eq!(dst, 200, "edit decision={dbody}");
                } else if tool == "edit_file" {
                    let path = data["path"].as_str().unwrap_or("");
                    if path == "src/lib.rs" {
                        let preview = data["diff_preview"].as_str().unwrap_or("");
                        if preview.contains("saturating_mul") {
                            saw_diff_preview = true;
                        }
                        let (dst, dbody) = http_json(
                            port,
                            "POST",
                            &format!("/v1/code/threads/{tid}/agent-run/{run_id}/decision"),
                            Some(json!({
                                "approval_id": approval_id,
                                "decision": "approve"
                            })),
                        );
                        assert_eq!(dst, 200, "approve decision={dbody}");
                    } else if path == "src/rejected.rs" {
                        let (dst, dbody) = http_json(
                            port,
                            "POST",
                            &format!("/v1/code/threads/{tid}/agent-run/{run_id}/decision"),
                            Some(json!({
                                "approval_id": approval_id,
                                "decision": "reject"
                            })),
                        );
                        assert_eq!(dst, 200, "reject decision={dbody}");
                    }
                }
            }
            "approval_resolved" => {
                if let Some(d) = data["decision"].as_str() {
                    resolved_decisions.push(d.to_string());
                }
                if data["tool"] == "run_command"
                    && board_card_ids(port, "alpha", "working").contains(&"card-ask-1".to_string())
                {
                    saw_resumed_working = true;
                }
            }
            "done" => {
                saw_done = true;
            }
            _ => {}
        },
    );

    assert!(saw_done, "expected done event");
    assert!(
        saw_needs_you,
        "card-ask-1 should move to needs_you while paused"
    );
    assert!(
        saw_resumed_working,
        "card-ask-1 should resume to working after approval"
    );
    assert!(
        saw_diff_preview,
        "edit_file approval must include diff_preview"
    );
    assert!(
        saw_edited_output && !saw_orig_output,
        "edited command should run instead of original"
    );
    assert_eq!(
        resolved_decisions,
        vec!["edit", "approve", "reject"],
        "unexpected decisions: {resolved_decisions:?}"
    );
    assert!(fs::read_to_string(repo.join("src/lib.rs"))
        .unwrap()
        .contains("saturating_mul"));
    assert!(
        !repo.join("src/rejected.rs").exists(),
        "rejected edit must not be written"
    );

    let (st, perms) = http_json(
        port,
        "GET",
        &format!("/v1/code/threads/{tid}/permissions?project=alpha"),
        None,
    );
    assert_eq!(st, 200, "permissions={perms}");
    let events = perms["events"].as_array().expect("permission events");
    assert!(
        events.iter().any(|e| e["type"] == "permission.requested"),
        "missing permission.requested: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "permission.answered" && e["decision"] == "edit"),
        "missing edit answer in permission log: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "permission.answered" && e["decision"] == "approve"),
        "missing approve answer in permission log: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "permission.answered" && e["decision"] == "reject"),
        "missing reject answer in permission log: {events:?}"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn ask_mode_approval_timeout_rejects_cleanly() {
    let (base, data, repo) = temp_workspace("ask-timeout");
    let llm = ScriptedMockLlm::start(|turn, _req| {
        if turn == 0 {
            "Creating marker file.\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"timeout_marker.txt\",\"summary\":\"Should timeout\",\"content\":\"TIMEOUT_FAIL\\n\"}}</tool_call>".to_string()
        } else {
            "Stopped after timeout.".to_string()
        }
    });
    let daemon = Daemon::spawn_with_env(&data, &repo, &[("JARVIS_APPROVAL_TIMEOUT_MS", "150")]);
    let port = daemon.port;
    register_llm(port, llm.port);

    let (st, created) = http_json(
        port,
        "POST",
        "/v1/code/threads",
        Some(json!({
            "project": "alpha",
            "title": "Ask timeout test",
            "workspace_mode": "local",
            "permission_mode": "ask"
        })),
    );
    assert_eq!(st, 201, "create={created}");
    let tid = created["id"].as_str().unwrap().to_string();

    let mut saw_timeout = false;
    let mut saw_done = false;
    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid}/agent-run"),
        json!({
            "project": "alpha",
            "prompt": "Create marker file",
            "mode": "ask",
            "max_steps": 3
        }),
        |evt, data| {
            if evt == "approval_resolved" && data["decision"] == "timeout" {
                saw_timeout = true;
            }
            if evt == "done" {
                saw_done = true;
            }
        },
    );

    assert!(saw_timeout, "expected timeout approval_resolved event");
    assert!(saw_done, "expected done event after timeout");
    assert!(
        !repo.join("timeout_marker.txt").exists(),
        "timed out edit must not write timeout_marker.txt"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn cancel_endpoint_stops_long_vm_command_and_emits_stopped_done() {
    let (base, data, repo) = temp_workspace("cancel-cmd");
    let llm = ScriptedMockLlm::start(|turn, _req| {
        if turn == 0 {
            "Running long VM command.\n<tool_call>{\"name\":\"run_command\",\"arguments\":{\"command\":\"echo CANCEL_LIVE && sleep 20\"}}</tool_call>".to_string()
        } else {
            "Done.".to_string()
        }
    });
    let daemon = Daemon::spawn(&data, &repo);
    let port = daemon.port;
    register_llm(port, llm.port);

    let (st, created) = http_json(
        port,
        "POST",
        "/v1/code/threads",
        Some(json!({
            "project": "alpha",
            "title": "Cancel running command",
            "workspace_mode": "local",
            "permission_mode": "auto_edit"
        })),
    );
    assert_eq!(st, 201, "create={created}");
    let tid = created["id"].as_str().unwrap().to_string();

    let mut run_id = String::new();
    let mut cancel_started: Option<Instant> = None;
    let mut stopped_flag = false;

    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid}/agent-run"),
        json!({
            "project": "alpha",
            "prompt": "Run sleep command",
            "mode": "auto",
            "max_steps": 3
        }),
        |evt, data| {
            if evt == "status" && run_id.is_empty() {
                if let Some(id) = data["run_id"].as_str() {
                    run_id = id.to_string();
                }
            } else if evt == "tool_output" {
                let line = data["line"].as_str().unwrap_or("");
                if line.contains("CANCEL_LIVE") && cancel_started.is_none() && !run_id.is_empty() {
                    cancel_started = Some(Instant::now());
                    let (cst, cbody) = http_json(
                        port,
                        "POST",
                        &format!("/v1/code/threads/{tid}/agent-run/{run_id}/cancel"),
                        Some(json!({})),
                    );
                    assert_eq!(cst, 200, "cancel={cbody}");
                }
            } else if evt == "done" {
                stopped_flag = data["stopped"].as_bool().unwrap_or(false);
            }
        },
    );

    let elapsed = cancel_started
        .expect("expected CANCEL_LIVE output")
        .elapsed();
    assert!(stopped_flag, "done event must set stopped=true");
    assert!(
        elapsed < Duration::from_secs(5),
        "cancel took too long: {elapsed:?}"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn retry_from_step_restores_file_checkpoints_before_rerun() {
    let (base, data, repo) = temp_workspace("retry-step");
    let v1_lib =
        "pub fn compute_tax(amount: i64, rate: i64) -> i64 {\n    (amount * rate) / 100 + 1\n}\n";
    let v2_lib =
        "pub fn compute_tax(amount: i64, rate: i64) -> i64 {\n    (amount * rate) / 100 + 2\n}\n";
    let llm = ScriptedMockLlm::start(move |turn, _req| {
        match turn {
        // Scenario A (Thread A): step 1 edits src/lib.rs -> v1, step 2 creates extra.txt, step 3 done; turn 3 is retry from step 2
        0 => format!("Step 1 edit.\n<tool_call>{{\"name\":\"edit_file\",\"arguments\":{{\"path\":\"src/lib.rs\",\"summary\":\"Step 1 v1\",\"content\":{}}}}}</tool_call>", json!(v1_lib)),
        1 => "Step 2 extra.\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"extra.txt\",\"summary\":\"Create extra\",\"content\":\"EXTRA_A\\n\"}}</tool_call>".to_string(),
        2 => "Thread A completed.".to_string(),
        3 => "Retried Thread A from step 2 without extra.txt.".to_string(),
        // Scenario B (Thread B): step 1 edits src/lib.rs -> v2, step 2 creates extra2.txt, step 3 done; turn 7 is retry from step 1
        4 => format!("Thread B step 1.\n<tool_call>{{\"name\":\"edit_file\",\"arguments\":{{\"path\":\"src/lib.rs\",\"summary\":\"Step 1 v2\",\"content\":{}}}}}</tool_call>", json!(v2_lib)),
        5 => "Thread B step 2.\n<tool_call>{\"name\":\"edit_file\",\"arguments\":{\"path\":\"extra2.txt\",\"summary\":\"Create extra2\",\"content\":\"EXTRA_B\\n\"}}</tool_call>".to_string(),
        6 => "Thread B completed.".to_string(),
        _ => "Retried Thread B from step 1 cleanly.".to_string(),
    }
    });
    let daemon = Daemon::spawn(&data, &repo);
    let port = daemon.port;
    register_llm(port, llm.port);

    // Scenario A: retry_from_step = 2 keeps step 1 edit (v1) and removes step 2 file (extra.txt)
    let (st, created_a) = http_json(
        port,
        "POST",
        "/v1/code/threads",
        Some(json!({
            "project": "alpha",
            "title": "Retry step 2",
            "workspace_mode": "local",
            "permission_mode": "auto_edit"
        })),
    );
    assert_eq!(st, 201);
    let tid_a = created_a["id"].as_str().unwrap().to_string();

    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid_a}/agent-run"),
        json!({ "project": "alpha", "prompt": "Run two edit steps", "mode": "auto", "max_steps": 5 }),
        |_, _| {},
    );
    assert!(
        repo.join("extra.txt").exists(),
        "extra.txt must exist before retry"
    );
    assert_eq!(fs::read_to_string(repo.join("src/lib.rs")).unwrap(), v1_lib);

    let (_, list_a) = http_json(port, "GET", "/v1/code/threads?project=alpha", None);
    let turn_id_a = list_a["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == tid_a)
        .unwrap()["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut restored_a: Vec<String> = Vec::new();
    let mut saw_restored_status_a = false;
    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid_a}/agent-run"),
        json!({
            "project": "alpha",
            "prompt": "",
            "retry_from_turn_id": turn_id_a,
            "retry_from_step": 2,
            "mode": "auto",
            "max_steps": 3
        }),
        |evt, data| {
            if evt == "status" && data["phase"] == "restored_checkpoint" {
                saw_restored_status_a = true;
                if let Some(files) = data["restored_files"].as_array() {
                    restored_a = files
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                }
            }
        },
    );
    assert!(
        saw_restored_status_a,
        "expected restored_checkpoint status for step 2"
    );
    assert!(
        restored_a.contains(&"extra.txt".to_string()),
        "restored_a={restored_a:?}"
    );
    assert!(
        !restored_a.contains(&"src/lib.rs".to_string()),
        "restored_a={restored_a:?}"
    );
    assert!(
        !repo.join("extra.txt").exists(),
        "extra.txt must be removed on retry_from_step=2"
    );
    assert_eq!(fs::read_to_string(repo.join("src/lib.rs")).unwrap(), v1_lib);

    // Scenario B: retry_from_step = 1 restores both step 1 (src/lib.rs -> v1) and step 2 (removes extra2.txt)
    let (st, created_b) = http_json(
        port,
        "POST",
        "/v1/code/threads",
        Some(json!({
            "project": "alpha",
            "title": "Retry step 1",
            "workspace_mode": "local",
            "permission_mode": "auto_edit"
        })),
    );
    assert_eq!(st, 201);
    let tid_b = created_b["id"].as_str().unwrap().to_string();

    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid_b}/agent-run"),
        json!({ "project": "alpha", "prompt": "Mutate both files", "mode": "auto", "max_steps": 5 }),
        |_, _| {},
    );
    assert!(repo.join("extra2.txt").exists());
    assert_eq!(fs::read_to_string(repo.join("src/lib.rs")).unwrap(), v2_lib);

    let (_, list_b) = http_json(port, "GET", "/v1/code/threads?project=alpha", None);
    let turn_id_b = list_b["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == tid_b)
        .unwrap()["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let mut restored_b: Vec<String> = Vec::new();
    let mut saw_restored_status_b = false;
    post_sse_stream(
        port,
        &format!("/v1/code/threads/{tid_b}/agent-run"),
        json!({
            "project": "alpha",
            "prompt": "",
            "retry_from_turn_id": turn_id_b,
            "retry_from_step": 1,
            "mode": "auto",
            "max_steps": 3
        }),
        |evt, data| {
            if evt == "status" && data["phase"] == "restored_checkpoint" {
                saw_restored_status_b = true;
                if let Some(files) = data["restored_files"].as_array() {
                    restored_b = files
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                }
            }
        },
    );
    assert!(
        saw_restored_status_b,
        "expected restored_checkpoint status for step 1"
    );
    assert!(
        restored_b.contains(&"src/lib.rs".to_string()),
        "restored_b={restored_b:?}"
    );
    assert!(
        restored_b.contains(&"extra2.txt".to_string()),
        "restored_b={restored_b:?}"
    );
    assert!(
        !repo.join("extra2.txt").exists(),
        "extra2.txt must be removed on retry_from_step=1"
    );
    assert_eq!(fs::read_to_string(repo.join("src/lib.rs")).unwrap(), v1_lib);

    let _ = fs::remove_dir_all(&base);
}
