//! HTTP acceptance for the Harness Studio routes.
//!
//! FR-11.2 diff, FR-11.7 agent production edit, FR-11.8 promotion stub.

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
        while start.elapsed() < Duration::from_secs(10) {
            if http(self.port, "GET", "/v1/health", None).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body).unwrap_or_else(|err| panic!("{err}"))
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

fn file(version: &str, instructions: &str) -> Value {
    json!({
        "id": "default",
        "version": version,
        "instructions": instructions,
        "model_routing": "frontier: plan",
        "context_policy": "surgical",
        "memory_policy": "names the banks a role may read",
        "skills": ["review"],
        "tools": ["shell"],
        "permissions": ["workspace-write"],
        "loop_budgets": {"max_iterations": 8, "max_tokens": 20000},
        "stop_conditions": ["tests-pass"]
    })
}

/// FR-11.2, FR-11.7, and FR-11.8 over the daemon: diff, recorded agent refusal, promotion stub.
#[test]
fn fr_11_routes_diff_agent_rejection_and_promotion_stub() {
    let dir = std::env::temp_dir().join(format!("jarvisd-harness-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let daemon = Daemon::spawn(&dir);

    let publish = json!({
        "actor": {"kind": "human", "id": "owner"},
        "file": file("1.0.0", "baseline instructions"),
    });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/versions",
        Some(&publish.to_string()),
    );
    assert_eq!(status, 201, "{body}");

    let next = json!({
        "actor": {"kind": "human", "id": "owner"},
        "file": file("1.1.0", "candidate instructions"),
    });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/versions",
        Some(&next.to_string()),
    );
    assert_eq!(status, 201, "{body}");

    let (status, body) = daemon.http(
        "GET",
        "/v1/projects/demo/harness/diff?from=1.0.0&to=1.1.0",
        None,
    );
    assert_eq!(status, 200, "{body}");
    let diff: Value = serde_json::from_str(&body).unwrap();
    let changes = diff["changes"].as_array().unwrap();
    assert!(changes.iter().any(|change| {
        change["field"] == "instructions"
            && change["before"] == "baseline instructions"
            && change["after"] == "candidate instructions"
    }));

    let edit = json!({"actor": {"kind": "agent", "id": "agent-1"}});
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/production/edit",
        Some(&edit.to_string()),
    );
    assert_eq!(status, 409, "{body}");
    let rejection: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(rejection["rejection"], "agent_production_edit");
    assert_eq!(rejection["recorded"], true);
    assert_eq!(
        rejection["message"],
        "agent cannot change the production harness"
    );

    let promote = json!({
        "actor": {"kind": "human", "id": "owner"},
        "version": "1.0.0",
        "evidence": "initial human approval",
    });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/promote",
        Some(&promote.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let approval: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(approval["deployed_to_live_agents"], false);
    assert_eq!(approval["effect"], "stub");
    assert_eq!(approval["evidence"], "initial human approval");

    let (status, body) = daemon.http("GET", "/v1/projects/demo/harness", None);
    assert_eq!(status, 200, "{body}");
    let snap: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(snap["production"], "1.0.0");
    assert_eq!(snap["mock_live_fleet_metrics"], "MOCK");
    assert_eq!(snap["mock_promotion_deploy"], "MOCK");
    assert_eq!(snap["deployed_to_live_agents"], false);
}

#[test]
fn harness_profiles_auto_select_and_card_pinning_over_http() {
    let dir = std::env::temp_dir().join(format!("jarvisd-harness-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let daemon = Daemon::spawn(&dir);

    // 1. Default 6 built-in task harnesses are listed out of the box
    let (status, body) = daemon.http("GET", "/v1/projects/demo/harness/profiles", None);
    assert_eq!(status, 200, "{body}");
    let catalog: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(catalog["auto_select_enabled"], true);
    assert_eq!(catalog["profiles"].as_array().unwrap().len(), 6);

    // 2. Auto-select picks security-auditor for auth/token tasks
    let sec_req = json!({
        "title": "Fix OAuth token leak in RBAC middleware",
        "touched_paths": ["crates/jarvis-rbac/src/auth.rs"],
        "lane": "working"
    });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/select",
        Some(&sec_req.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let picked: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(picked["selected"]["id"], "security-auditor");
    assert_eq!(picked["selection_mode"], "auto");

    // 3. Create custom harness via POST /profiles and confirm automatic routing picks it
    let custom = json!({
        "id": "perf-tuner",
        "name": "Performance Tuner",
        "tagline": "Benchmarks and latency optimization.",
        "accent": "cyan",
        "file": {
            "id": "perf-tuner",
            "version": "1.0.0",
            "instructions": "Measure flamegraphs before and after optimization.",
            "model_routing": "frontier: profile",
            "context_policy": "surgical",
            "memory_policy": "project-and-lessons",
            "skills": ["test"],
            "tools": ["shell", "filesystem"],
            "permissions": ["workspace-write", "run-tests"],
            "loop_budgets": { "max_iterations": 10, "max_tokens": 50000 },
            "stop_conditions": ["tests-pass"]
        },
        "task_match": {
            "task_types": ["performance"],
            "keywords": ["flamegraph", "latency", "p99", "throughput"],
            "path_patterns": ["benches/"],
            "lanes": ["ready", "working"],
            "sizes": ["M", "L"],
            "priority": 88,
            "enabled": true
        }
    });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/profiles",
        Some(&custom.to_string()),
    );
    assert_eq!(status, 201, "{body}");

    let perf_req = json!({
        "title": "Cut p99 latency with flamegraph profiling",
        "touched_paths": ["benches/event_log.rs"],
        "card_id": "card-perf-1"
    });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/select",
        Some(&perf_req.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let perf_pick: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(perf_pick["selected"]["id"], "perf-tuner");
    assert_eq!(perf_pick["selection_mode"], "auto");

    // 4. Pin card-perf-1 to qa-verifier, verify manual override, then reset to auto
    let pin = json!({ "harness_id": "qa-verifier" });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/cards/card-perf-1/assign",
        Some(&pin.to_string()),
    );
    assert_eq!(status, 200, "{body}");

    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/select",
        Some(&perf_req.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let pinned_pick: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(pinned_pick["selected"]["id"], "qa-verifier");
    assert_eq!(pinned_pick["selection_mode"], "manual_override");
    assert_eq!(pinned_pick["pinned_on_card"], true);

    let unpin = json!({ "harness_id": null });
    let (status, body) = daemon.http(
        "POST",
        "/v1/projects/demo/harness/cards/card-perf-1/assign",
        Some(&unpin.to_string()),
    );
    assert_eq!(status, 200, "{body}");

    // 5. Delete custom profile
    let (status, body) = daemon.http(
        "DELETE",
        "/v1/projects/demo/harness/profiles/perf-tuner",
        None,
    );
    assert_eq!(status, 200, "{body}");
    let after_del: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(after_del["profiles"].as_array().unwrap().len(), 6);
}
