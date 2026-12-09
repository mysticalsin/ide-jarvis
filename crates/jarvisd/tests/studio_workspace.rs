//! Integration tests for `GET /v1/studio/workspace`:
//! - Aggregates multi-project boards, progress %, and honest status labels
//! - Orders cross-project tasks by urgency (`needs_you` first)
//! - Surfaces actionable Inbox items and reflects 1-click approval immediately
//! - Projects real chronological activity from the append-only event log

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

struct Daemon {
    child: Child,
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

    fn http_json(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let serialized = body.map(|v| v.to_string());
        let (status, raw) = http_raw(self.port, method, path, serialized.as_deref())
            .expect("HTTP request to jarvisd");
        let parsed = serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "raw": raw }));
        (status, parsed)
    }

    fn import_jsonl(&self, project: &str, lines: &[Value]) -> u16 {
        let body = lines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let (status, _) = http_raw(
            self.port,
            "POST",
            &format!("/v1/projects/{project}/import"),
            Some(&body),
        )
        .expect("import jsonl");
        status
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
) -> std::io::Result<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let payload = body.unwrap_or("");
    let content_type = if path.ends_with("/import") {
        "application/x-ndjson"
    } else {
        "application/json"
    };
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(req.as_bytes())?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (head, body_part) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, body_part.to_owned()))
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "jarvis-studio-ws-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn studio_workspace_projects_progress_inbox_activity_and_approval() {
    let data = temp_dir("main");
    let daemon = Daemon::spawn(&data);

    // Register two projects
    let (s1, _) = daemon.http_json(
        "POST",
        "/v1/projects",
        Some(json!({ "id": "web-app", "name": "Web App" })),
    );
    assert_eq!(s1, 201);
    let (s2, _) = daemon.http_json(
        "POST",
        "/v1/projects",
        Some(json!({ "id": "mobile-kit", "name": "Mobile Kit" })),
    );
    assert_eq!(s2, 201);

    // Import real event-sourced history across both projects
    let st_web = daemon.import_jsonl(
        "web-app",
        &[
            json!({
                "id": "w1", "seq": 1, "ts_ms": 1000, "org_id": "local",
                "project_id": "web-app", "card_id": "auth-flow", "agent_id": "claude-code",
                "kind": { "type": "idea_captured", "title": "Ship OAuth login" }
            }),
            json!({
                "id": "w2", "seq": 2, "ts_ms": 1100, "org_id": "local",
                "project_id": "web-app", "card_id": "auth-flow", "agent_id": "claude-code",
                "kind": { "type": "spec_approved", "spec_ref": "specs/auth.md", "size": "m", "touched_paths": ["src/auth.ts"] }
            }),
            json!({
                "id": "w3", "seq": 3, "ts_ms": 1200, "org_id": "local",
                "project_id": "web-app", "card_id": "auth-flow", "agent_id": "claude-code",
                "kind": { "type": "task_ready" }
            }),
            json!({
                "id": "w4", "seq": 4, "ts_ms": 1300, "org_id": "local",
                "project_id": "web-app", "card_id": "auth-flow", "agent_id": "claude-code",
                "kind": { "type": "agent_started", "family": "anthropic", "workspace": { "kind": "worktree", "path": "/tmp/wt-auth" }, "branch": "jarvis/auth-flow" }
            }),
            json!({
                "id": "w5", "seq": 5, "ts_ms": 1400, "org_id": "local",
                "project_id": "web-app", "card_id": "auth-flow", "agent_id": "claude-code",
                "kind": { "type": "agent_needs_input", "reason": "Approve schema migration" }
            }),
            json!({
                "id": "w6", "seq": 1, "ts_ms": 1500, "org_id": "local",
                "project_id": "web-app", "card_id": "docs-polish", "agent_id": "codex",
                "kind": { "type": "idea_captured", "title": "Polish onboarding copy" }
            }),
        ],
    );
    assert_eq!(st_web, 200);

    let st_mob = daemon.import_jsonl(
        "mobile-kit",
        &[
            json!({
                "id": "m1", "seq": 1, "ts_ms": 2000, "org_id": "local",
                "project_id": "mobile-kit", "card_id": "push-sync", "agent_id": "codex",
                "kind": { "type": "idea_captured", "title": "Push notification sync" }
            }),
            json!({
                "id": "m2", "seq": 2, "ts_ms": 2100, "org_id": "local",
                "project_id": "mobile-kit", "card_id": "push-sync", "agent_id": "codex",
                "kind": { "type": "spec_approved", "spec_ref": "specs/push.md", "size": "s", "touched_paths": ["src/push.ts"] }
            }),
            json!({
                "id": "m3", "seq": 3, "ts_ms": 2200, "org_id": "local",
                "project_id": "mobile-kit", "card_id": "push-sync", "agent_id": "codex",
                "kind": { "type": "task_ready" }
            }),
            json!({
                "id": "m4", "seq": 4, "ts_ms": 2300, "org_id": "local",
                "project_id": "mobile-kit", "card_id": "push-sync", "agent_id": "codex",
                "kind": { "type": "agent_started", "family": "open_ai", "workspace": { "kind": "worktree", "path": "/tmp/wt-push" }, "branch": "jarvis/push-sync" }
            }),
        ],
    );
    assert_eq!(st_mob, 200);

    // 1. Fetch global studio workspace projection
    let (status, ws) = daemon.http_json("GET", "/v1/studio/workspace?limit=10", None);
    assert_eq!(status, 200);
    assert_eq!(ws["summary"]["open_tasks"], 3);
    assert_eq!(ws["summary"]["needs_you"], 1);
    assert_eq!(ws["summary"]["working_tasks"], 1);
    assert_eq!(ws["summary"]["projects_needing_attention"], 1);

    // Tasks ordered by urgency: needs_you first, working second, ideas third
    let tasks = ws["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0]["card_id"], "auth-flow");
    assert_eq!(tasks[0]["lane"], "needs_you");
    assert_eq!(tasks[1]["card_id"], "push-sync");
    assert_eq!(tasks[1]["lane"], "working");
    assert_eq!(tasks[2]["card_id"], "docs-polish");
    assert_eq!(tasks[2]["lane"], "ideas");

    // Inbox captures needs_you with exact reason
    let inbox = ws["inbox"].as_array().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0]["kind"], "needs_you");
    assert_eq!(inbox[0]["card_id"], "auth-flow");
    assert_eq!(inbox[0]["reason"], "Approve schema migration");

    // Projects list computes honest status & agent lists
    let projects = ws["projects"].as_array().unwrap();
    let web_proj = projects.iter().find(|p| p["id"] == "web-app").unwrap();
    assert_eq!(web_proj["status"], "needs_attention");
    assert_eq!(web_proj["needs_you"], 1);
    assert_eq!(web_proj["active_cards"], 2);
    let mob_proj = projects.iter().find(|p| p["id"] == "mobile-kit").unwrap();
    assert_eq!(mob_proj["status"], "in_progress");
    assert_eq!(mob_proj["working"], 1);

    // Activity stream is newest-first from the append-only event log
    let activity = ws["activity"].as_array().unwrap();
    assert_eq!(activity.len(), 10);
    assert_eq!(activity[0]["id"], "m4");
    assert_eq!(activity[0]["event_type"], "agent_started");
    assert_eq!(activity[0]["project_id"], "mobile-kit");

    // 2. Project filter limits tasks & activity cleanly
    let (status_f, filtered) =
        daemon.http_json("GET", "/v1/studio/workspace?project=mobile-kit", None);
    assert_eq!(status_f, 200);
    assert_eq!(filtered["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["tasks"][0]["card_id"], "push-sync");
    assert!(filtered["activity"]
        .as_array()
        .unwrap()
        .iter()
        .all(|ev| ev["project_id"] == "mobile-kit"));

    // 3. Approving the Inbox item clears needs_you and resumes working immediately
    let (st_app, _) = daemon.http_json(
        "POST",
        "/v1/fleet/approvals/web-app/auth-flow",
        Some(json!({ "decision": "approve" })),
    );
    assert_eq!(st_app, 200);

    let (status_after, after) = daemon.http_json("GET", "/v1/studio/workspace", None);
    assert_eq!(status_after, 200);
    assert_eq!(after["summary"]["needs_you"], 0);
    assert_eq!(after["summary"]["working_tasks"], 2);
    assert_eq!(after["inbox"].as_array().unwrap().len(), 0);
    assert_eq!(after["activity"][0]["event_type"], "agent_resumed");

    let _ = fs::remove_dir_all(&data);
}
