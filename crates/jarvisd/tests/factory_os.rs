//! Integration tests for Factory OS backend modules:
//! - MXterm-grade Control Room (`control_mx.rs`): CLI catalog, real PTY spawn/write/chat/resize/kill,
//!   fixed & custom Command Recipes, append-only Room bus + LLM reply + Markdown export,
//!   real host telemetry, real measured LLM Token Meter, and Remote Pairing & Pane Sharing.
//! - Global Fleet & Autopilot (`fleet.rs`): multi-project overview, 1-click Needs-You approval,
//!   real Cargo/NPM workspace dependency & blast-radius impact graph, and persistent Autopilot
//!   mission lifecycle + Board dispatch.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct MockLlm {
    port: u16,
}

impl MockLlm {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0u8; 16384];
                let _ = stream.read(&mut buf);
                let body = json!({
                    "id": "chatcmpl-factory-os",
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": "Coordinator reviewed the room state: all panes healthy."
                        }
                    }],
                    "usage": { "prompt_tokens": 64, "completion_tokens": 19 }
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
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if http(port, "GET", "/v1/health", None).is_ok() {
                return daemon;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body).unwrap_or_else(|e| panic!("{e}"))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let body = body.unwrap_or("");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    stream
        .write_all(body.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad response: {text}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or("missing status")?;
    Ok((code, rest.to_owned()))
}

#[test]
fn factory_os_mxterm_control_room_and_global_fleet_autopilot() {
    let base: PathBuf = std::env::temp_dir().join(format!("jarvisd-fos-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();

    let mock_llm = MockLlm::start();
    let daemon = Daemon::spawn(&data, repo_root);

    // 1. Honest CLI catalog detects real installed tools on PATH.
    let (st, body) = daemon.http("GET", "/v1/control/cli-catalog", None);
    assert_eq!(st, 200, "{body}");
    let catalog: Value = serde_json::from_str(&body).unwrap();
    assert!(catalog["installed_count"].as_u64().unwrap() >= 2);
    assert!(catalog["clis"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "shell" && c["installed"] == true));

    // 2. Spawn live PTY pane, write command, inspect Chat View, resize, and kill.
    let (st, body) = daemon.http(
        "POST",
        "/v1/control/panes",
        Some(
            &json!({ "project_id": "jarvis", "preset": "shell", "label": "ops-shell" }).to_string(),
        ),
    );
    assert_eq!(st, 201, "{body}");
    let pane_id = serde_json::from_str::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (st, body) = daemon.http(
        "POST",
        &format!("/v1/control/panes/{pane_id}/write"),
        Some(&json!({ "input": "echo FACTORY_OS_PTY_MARKER", "newline": true }).to_string()),
    );
    assert_eq!(st, 200, "{body}");

    let mut saw_marker = false;
    for _ in 0..25 {
        thread::sleep(Duration::from_millis(80));
        let (st, chat_body) =
            daemon.http("GET", &format!("/v1/control/panes/{pane_id}/chat"), None);
        assert_eq!(st, 200, "{chat_body}");
        if chat_body.contains("FACTORY_OS_PTY_MARKER") {
            saw_marker = true;
            break;
        }
    }
    assert!(saw_marker, "chat view did not capture live PTY output");

    let (st, _) = daemon.http(
        "POST",
        &format!("/v1/control/panes/{pane_id}/resize"),
        Some(&json!({ "cols": 120, "rows": 32 }).to_string()),
    );
    assert_eq!(st, 200);

    // 3. Built-in & custom Command Recipes (Ctrl+J).
    let (st, body) = daemon.http("GET", "/v1/control/recipes?q=worktree", None);
    assert_eq!(st, 200, "{body}");
    assert!(body.contains("git worktree list"));

    let (st, body) = daemon.http(
        "POST",
        "/v1/control/recipes",
        Some(
            &json!({
                "title": "Workspace Cargo Check",
                "category": "Rust",
                "command": "cargo check --workspace",
                "description": "Fast compile check"
            })
            .to_string(),
        ),
    );
    assert_eq!(st, 201, "{body}");
    let custom_id = serde_json::from_str::<Value>(&body).unwrap()["recipe"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (st, _) = daemon.http("DELETE", &format!("/v1/control/recipes/{custom_id}"), None);
    assert_eq!(st, 204);

    // 4. Connect local mock LLM -> post Control Room message with ask_llm=true -> verify measured Token Meter + Markdown export.
    let (st, body) = daemon.http(
        "POST",
        "/v1/llm/providers",
        Some(
            &json!({
                "id": "mock-fos",
                "name": "Mock Factory LLM",
                "protocol": "openai_compatible",
                "base_url": format!("http://127.0.0.1:{}/v1", mock_llm.port),
                "default_model": "gpt-5.4",
                "auth_mode": "none",
                "is_default": true
            })
            .to_string(),
        ),
    );
    assert_eq!(st, 200, "{body}");

    let (st, body) = daemon.http(
        "POST",
        "/v1/control/room/messages",
        Some(
            &json!({
                "sender": "Lead",
                "target": "Everyone",
                "mode": "probe",
                "body": "Status check across active panes?",
                "ask_llm": true,
                "project": "jarvis"
            })
            .to_string(),
        ),
    );
    assert_eq!(st, 201, "{body}");
    let room_post: Value = serde_json::from_str(&body).unwrap();
    assert!(room_post["reply"]["body"]
        .as_str()
        .unwrap()
        .contains("all panes healthy"));

    let (st, md_body) = daemon.http("GET", "/v1/control/room/export.md", None);
    assert_eq!(st, 200);
    assert!(md_body.contains("# IDE Jarvis — Control Room Transcript"));
    assert!(md_body.contains("Status check across active panes?"));

    // Measured Token Meter recorded exact 64 + 19 = 83 tokens from the LLM call!
    let (st, tok_body) = daemon.http("GET", "/v1/control/tokens", None);
    assert_eq!(st, 200, "{tok_body}");
    let tokens: Value = serde_json::from_str(&tok_body).unwrap();
    assert_eq!(tokens["measured"], true);
    assert_eq!(tokens["total_calls"], 1);
    assert_eq!(tokens["total_tokens"], 83);

    // 5. Real host telemetry + Remote Access pairing & per-pane sharing.
    let (st, tel_body) = daemon.http("GET", "/v1/control/telemetry", None);
    assert_eq!(st, 200, "{tel_body}");
    let tel: Value = serde_json::from_str(&tel_body).unwrap();
    assert_eq!(tel["measured"], true);
    assert!(tel["mem_total_mb"].as_u64().unwrap() > 0);

    let (st, pair_body) = daemon.http(
        "POST",
        "/v1/control/remote/pair",
        Some(&json!({ "label": "iPhone", "ttl_mins": 30 }).to_string()),
    );
    assert_eq!(st, 201, "{pair_body}");
    let code = serde_json::from_str::<Value>(&pair_body).unwrap()["pairing"]["code"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(code.len(), 6);

    let (st, _) = daemon.http(
        "POST",
        "/v1/control/remote/share",
        Some(&json!({ "pane_id": pane_id, "mode": "view", "ttl_mins": 45 }).to_string()),
    );
    assert_eq!(st, 200);

    let (st, _) = daemon.http("DELETE", &format!("/v1/control/remote/pair/{code}"), None);
    assert_eq!(st, 204);

    // Kill the spawned PTY pane cleanly.
    let (st, _) = daemon.http("POST", &format!("/v1/control/panes/{pane_id}/kill"), None);
    assert_eq!(st, 200);

    // 6. Real Cargo/NPM Workspace Architecture & Transitive Blast Radius on jarvis-events.
    let (st, arch_body) = daemon.http("GET", "/v1/fleet/architecture?focus=jarvis-events", None);
    assert_eq!(st, 200, "{arch_body}");
    let arch: Value = serde_json::from_str(&arch_body).unwrap();
    assert!(arch["package_count"].as_u64().unwrap() >= 10);
    let affected = arch["impact"]["transitive_affected"].as_array().unwrap();
    assert!(
        affected.iter().any(|v| v == "jarvisd"),
        "jarvisd should be transitively impacted by jarvis-events: {affected:?}"
    );

    // 7. Factory Autopilot Mission -> Pause -> Resume -> Dispatch real cards onto Board -> Fleet Overview.
    let (st, m_body) = daemon.http(
        "POST",
        "/v1/fleet/missions",
        Some(
            &json!({
                "project_id": "fleet-demo",
                "goal": "Ship zero-downtime webhook signing",
                "acceptance_criteria": ["HMAC SHA-256 verified", "Replay window enforced"],
                "autonomy_level": "supervised"
            })
            .to_string(),
        ),
    );
    assert_eq!(st, 201, "{m_body}");
    let mission_id = serde_json::from_str::<Value>(&m_body).unwrap()["mission"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (st, pause_body) = daemon.http(
        "POST",
        &format!("/v1/fleet/missions/{mission_id}/state"),
        Some(&json!({ "status": "paused", "autonomy_level": "assisted" }).to_string()),
    );
    assert_eq!(st, 200, "{pause_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&pause_body).unwrap()["mission"]["status"],
        "paused"
    );

    let (st, disp_body) = daemon.http(
        "POST",
        &format!("/v1/fleet/missions/{mission_id}/dispatch"),
        None,
    );
    assert_eq!(st, 200, "{disp_body}");
    let dispatched: Value = serde_json::from_str(&disp_body).unwrap();
    assert_eq!(dispatched["dispatched_cards"].as_array().unwrap().len(), 4);

    // Verify Global Fleet Overview reflects the newly dispatched cards in project fleet-demo.
    let (st, ov_body) = daemon.http("GET", "/v1/fleet/overview", None);
    assert_eq!(st, 200, "{ov_body}");
    let ov: Value = serde_json::from_str(&ov_body).unwrap();
    assert!(ov["projects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == "fleet-demo" && p["total_cards"] == 4));
}
