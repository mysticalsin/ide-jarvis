//! Factory workflow interactions beyond the 12-stage projection.
//!
//! Saving a graph writes versioned JSON. It does not append events.
//! A run stays unexecuted. Recovery is recorded only when the event log
//! already shows that node failed.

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
        while start.elapsed() < Duration::from_secs(8) {
            if http(self.port, "GET", "/v1/health", None).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let (status, raw) = http(self.port, method, path, body).unwrap();
        let value = if raw.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&raw).unwrap_or_else(|err| panic!("{err}: {raw}"))
        };
        (status, value)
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
        head.push_str("Content-Type: application/json\r\n");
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

fn blank(name: &str) -> Value {
    json!({
        "name": name,
        "template": "",
        "template_id": "",
        "version": 0,
        "next_id": 1,
        "nodes": [],
        "edges": [],
        "pending_commands": []
    })
}

fn qa_log() -> String {
    let kinds = [
        json!({"type": "idea_captured", "title": "QA failure routing"}),
        json!({"type": "spec_approved", "spec_ref": "openspec/changes/qa-fail", "size": "m"}),
        json!({"type": "task_ready"}),
        json!({"type": "agent_started", "family": "anthropic", "workspace": {"kind": "worktree", "path": "/wt/x"}, "branch": "jarvis/qa-fail"}),
        json!({"type": "agent_finished"}),
        json!({"type": "review_verdict", "family": "open_ai", "passed": true, "head_sha": "abc"}),
        json!({"type": "qa_result", "passed": false, "evidence": "qa/fail"}),
    ];
    kinds
        .into_iter()
        .enumerate()
        .map(|(index, kind)| {
            json!({
                "id": format!("qa-{}", index + 1),
                "seq": index + 1,
                "ts_ms": index * 100,
                "org_id": "amaris",
                "project_id": "qa-fail",
                "card_id": "qa-fail",
                "agent_id": "devon",
                "kind": kind,
            })
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Versioned workflow JSON loads back after a restart, including a repo copy,
/// and a false execution flag is stored as MOCK.
#[test]
fn workflow_json_is_versioned_in_the_data_dir_and_the_repo_and_survives_restart() {
    let root = std::env::temp_dir().join(format!("jarvis-wf-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = root.join("data");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let daemon = Daemon::spawn(&data);
    let (status, templates) = daemon.http("GET", "/v1/workflow-templates", None);
    assert_eq!(status, 200);
    assert_eq!(templates["templates"].as_array().unwrap().len(), 5);

    let (status, template) = daemon.http(
        "POST",
        "/v1/workflow-ops",
        Some(
            &json!({
                "workflow": blank("factory-graph"),
                "action": { "op": "from_template", "template_id": "seven-agent-chain" }
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 200, "{template}");
    assert_eq!(template["workflow"]["nodes"].as_array().unwrap().len(), 7);

    let mut claimed = template["workflow"].clone();
    claimed["pending_commands"] = json!([{
        "action": "retry",
        "node_id": "researcher",
        "to": null,
        "executed": true,
        "label": "done"
    }]);
    let (status, saved) = daemon.http(
        "POST",
        "/v1/projects/qa-fail/workflows/factory-graph",
        Some(
            &json!({
                "workflow": claimed,
                "repo": repo,
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["path"], "workflows/qa-fail/factory-graph.json");
    assert_eq!(saved["repo_path"], ".jarvis/workflows/factory-graph.json");
    assert_eq!(saved["workflow"]["pending_commands"][0]["executed"], false);
    assert_eq!(saved["workflow"]["pending_commands"][0]["label"], "MOCK");

    let repo_file = fs::read_to_string(repo.join(".jarvis/workflows/factory-graph.json")).unwrap();
    let repo_version =
        fs::read_to_string(repo.join(".jarvis/workflows/factory-graph.v1.json")).unwrap();
    assert_eq!(repo_file, repo_version);
    assert!(repo_file.contains("Seven-agent chain"));
    assert!(!repo_file.contains("tokens") && !repo_file.contains("cost"));

    let (status, second) = daemon.http(
        "POST",
        "/v1/projects/qa-fail/workflows/factory-graph",
        Some(&json!({ "workflow": saved["workflow"] }).to_string()),
    );
    assert_eq!(status, 200, "{second}");
    assert_eq!(second["version"], 2);
    let (status, old) = daemon.http(
        "GET",
        "/v1/projects/qa-fail/workflows/factory-graph/versions/1",
        None,
    );
    assert_eq!(status, 200, "{old}");
    assert_eq!(old["workflow"]["version"], 1);
    assert_eq!(old["workflow"]["nodes"].as_array().unwrap().len(), 7);

    let (status, rejected) = daemon.http(
        "POST",
        "/v1/projects/qa-fail/workflows/bad.name",
        Some(&json!({ "workflow": blank("nope") }).to_string()),
    );
    assert_eq!(status, 400, "{rejected}");
    drop(daemon);

    let daemon = Daemon::spawn(&data);
    let (status, loaded) = daemon.http("GET", "/v1/projects/qa-fail/workflows/factory-graph", None);
    assert_eq!(status, 200, "{loaded}");
    assert_eq!(loaded["version"], 2);
    assert_eq!(loaded["workflow"]["template"], "Seven-agent chain");
    assert_eq!(loaded["workflow"]["pending_commands"][0]["executed"], false);
    let _ = fs::remove_dir_all(&root);
}

/// Run and recover do not append events. Recover records a plan only when the
/// projected stage is already failed.
#[test]
fn run_and_recover_do_not_append_events_and_recovery_needs_a_live_failure() {
    let root = std::env::temp_dir().join(format!("jarvis-wf-run-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = root.join("data");
    let daemon = Daemon::spawn(&data);

    let (status, template) = daemon.http(
        "POST",
        "/v1/workflow-ops",
        Some(
            &json!({
                "workflow": blank("factory-graph"),
                "action": { "op": "from_template", "template_id": "software-factory-12-stage" }
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 200, "{template}");
    let workflow = template["workflow"].clone();

    let (status, refused) = daemon.http(
        "POST",
        "/v1/projects/qa-fail/workflow-recover",
        Some(
            &json!({
                "workflow": workflow,
                "action": "retry",
                "node_id": "working"
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 409, "{refused}");
    assert_eq!(refused["fault"]["code"], "no_live_failure");
    assert_eq!(refused["fault"]["node_id"], "working");

    let (status, imported) = daemon.http("POST", "/v1/projects/qa-fail/import", Some(&qa_log()));
    assert_eq!(status, 200, "{imported}");
    let (status, board) = daemon.http("GET", "/v1/projects/qa-fail/board", None);
    assert_eq!(status, 200);
    let (status, factory) = daemon.http("GET", "/v1/projects/qa-fail/factory", None);
    assert_eq!(status, 200);
    assert_eq!(factory["source"], "event_log");
    assert_eq!(factory["stages"].as_array().unwrap().len(), 12);
    let working = factory["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stage| stage["id"] == "working")
        .unwrap();
    assert_eq!(working["state"], "failed");

    let (status, recovered) = daemon.http(
        "POST",
        "/v1/projects/qa-fail/workflow-recover",
        Some(
            &json!({
                "workflow": workflow,
                "action": "send_back",
                "node_id": "working",
                "to": "ready"
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 200, "{recovered}");
    assert_eq!(recovered["plan"]["executed"], false);
    assert_eq!(recovered["plan"]["label"], "MOCK");
    assert_eq!(
        recovered["plan"]["reason"],
        "recorded only; no workflow runner"
    );
    assert_eq!(
        recovered["workflow"]["pending_commands"][0]["executed"],
        false
    );

    let (status, later) = daemon.http(
        "POST",
        "/v1/projects/qa-fail/workflow-recover",
        Some(
            &json!({
                "workflow": workflow,
                "action": "send_back",
                "node_id": "working",
                "to": "shipped"
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 409, "{later}");
    assert_eq!(later["fault"]["code"], "not_earlier");
    assert_eq!(later["fault"]["node_id"], "shipped");

    let mut gate = blank("gate");
    let (status, added) = daemon.http(
        "POST",
        "/v1/workflow-ops",
        Some(
            &json!({
                "workflow": gate,
                "action": { "op": "add_node", "kind": "gate", "x": 0, "y": 0 }
            })
            .to_string(),
        ),
    );
    assert_eq!(status, 200, "{added}");
    gate = added["workflow"].clone();
    let gate_id = added["added_id"].as_str().unwrap();
    let (status, report) = daemon.http(
        "POST",
        "/v1/workflow-run",
        Some(&json!({ "workflow": gate }).to_string()),
    );
    assert_eq!(status, 409, "{report}");
    assert_eq!(report["executed"], false);
    assert_eq!(report["label"], "MOCK");
    assert_eq!(report["reason"], "refused");
    assert_eq!(report["faults"][0]["code"], "gate_without_failure_edge");
    assert_eq!(report["faults"][0]["node_id"], gate_id);

    let (status, legal) = daemon.http(
        "POST",
        "/v1/workflow-run",
        Some(&json!({ "workflow": workflow }).to_string()),
    );
    assert_eq!(status, 200, "{legal}");
    assert_eq!(legal["executed"], false);
    assert_eq!(legal["label"], "MOCK");
    assert_eq!(
        legal["reason"],
        "no workflow runner; the event log is unchanged"
    );
    assert!(legal["faults"].as_array().unwrap().is_empty());

    let (status, after) = daemon.http("GET", "/v1/projects/qa-fail/board", None);
    assert_eq!(status, 200);
    assert_eq!(after, board, "workflow routes must not append events");
    let _ = fs::remove_dir_all(&root);
}
