//! The board projection reads `gates.json` and overlays recorded gate results.
//! An unrun gate is not marked passed.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_ORG_TOKENS", "dev=amaris")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        daemon.wait_ready();
        daemon
    }

    fn wait_ready(&self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if http(self.port, "GET", "/v1/health", None).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body).unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    use std::net::TcpStream;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    let body = body.unwrap_or("");
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        head.push_str("Content-Type: application/x-ndjson\r\n");
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    stream
        .write_all(body.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad response {text}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("missing status")?;
    Ok((code, rest.to_owned()))
}

/// When the worktree gates.json is read, the board lists each gate and leaves builtins not run.
#[test]
fn when_the_worktree_gates_json_is_read_the_board_lists_each_gate_and_leaves_builtins_not_run() {
    let dir = std::env::temp_dir().join(format!(
        "jarvis-factory-gates-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let work = dir.join("repo");
    fs::create_dir_all(&work).unwrap();
    let init = Command::new("git")
        .args(["init"])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    fs::write(
        work.join("gates.json"),
        serde_json::to_string(&json!({
            "builtin": ["secrets"],
            "commands": [
                {"id": "unit", "argv": ["python3", "-c", "print(1)"]},
                {"id": "advice", "argv": ["python3", "-c", "raise SystemExit(1)"], "advisory": true}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let path = work.to_string_lossy();
    let lines = [
        event(1, "idea_captured", json!({"title": "Gate card"})),
        event(
            2,
            "spec_approved",
            json!({"spec_ref": "openspec/changes/x", "size": "s"}),
        ),
        event(3, "task_ready", json!({})),
        event(
            4,
            "agent_started",
            json!({
                "family": "anthropic",
                "workspace": {"kind": "worktree", "path": path},
                "branch": "jarvis/gates"
            }),
        ),
        event(
            5,
            "gate_result",
            json!({"gate": "unit", "passed": true, "evidence": "runs/unit.log"}),
        ),
    ];
    let body = lines
        .into_iter()
        .map(|line| {
            let mut event = line;
            event["card_id"] = json!("gate-card");
            event.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let daemon = Daemon::spawn(&dir.join("data"));
    let (status, imported) = daemon.http(
        "POST",
        "/v1/projects/jarvis/import",
        Some(&format!("{body}\n")),
    );
    assert_eq!(status, 200, "{imported}");
    let imported: Value = serde_json::from_str(&imported).unwrap();
    assert_eq!(imported["rejections"], 0, "{imported}");
    let (status, raw) = daemon.http("GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{raw}");
    let board: Value = serde_json::from_str(&raw).unwrap();
    let card = board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|column| column["lane"] == "working")
        .and_then(|column| column["cards"].as_array())
        .and_then(|cards| cards.iter().find(|card| card["id"] == "gate-card"))
        .unwrap_or_else(|| panic!("gate-card not in working: {board}"));
    let gates = card["gates"].as_array().expect("gates projection");
    let ids: Vec<&str> = gates
        .iter()
        .filter_map(|gate| gate["id"].as_str())
        .collect();
    assert_eq!(ids, ["secrets", "unit", "advice"], "{gates:?}");
    let secrets = gates.iter().find(|gate| gate["id"] == "secrets").unwrap();
    assert!(
        secrets["passed"].is_null(),
        "builtin secrets is not run: {secrets}"
    );
    assert_eq!(secrets["source"], "builtin");
    let unit = gates.iter().find(|gate| gate["id"] == "unit").unwrap();
    assert_eq!(unit["passed"], true, "{unit}");
    assert_eq!(unit["evidence"], "runs/unit.log");
    let advice = gates.iter().find(|gate| gate["id"] == "advice").unwrap();
    assert!(advice["passed"].is_null(), "advice was not run: {advice}");
    assert_eq!(advice["advisory"], true);
    assert!(
        gates
            .iter()
            .all(|gate| gate["id"] == "unit" || gate["passed"] != true),
        "only the recorded result is a pass: {gates:?}"
    );
    assert!(card["ci_passed"].is_null(), "{card}");
    assert!(card["merge_approved_by"].is_null(), "{card}");
}

fn event(seq: u64, kind: &str, mut fields: Value) -> Value {
    fields["type"] = json!(kind);
    json!({
        "id": format!("e{seq}"),
        "seq": seq,
        "ts_ms": seq,
        "org_id": "amaris",
        "project_id": "jarvis",
        "kind": fields,
    })
}
