//! End-to-end integration tests for:
//! 1. Per-project isolated VM/sandbox (`/v1/vms`, `/v1/projects/{p}/vm/*`) — start, isolated exec
//!    with cleared secrets, egress SSRF blocking, snapshots + restore, interactive VM PTY shell, stop.
//! 2. Code Intelligence (`/v1/code/search`, `/replace`, `/symbols`, `/lsp/*`, `/complete`).
//! 3. Autonomous Multi-Step Streaming Agent Loop (`/v1/code/threads/{id}/agent-run` over SSE)
//!    invoking real workspace tools + VM-isolated `run_command` and persisting `tool_calls`.

use std::fs;
use std::io::{Read, Write};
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

struct Daemon {
    child: Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path, workspace: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_WORKSPACE_ROOT", workspace)
            .env("TOP_SECRET_HOST_KEY", "should-never-enter-vm")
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
