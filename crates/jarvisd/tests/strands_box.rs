//! Integration tests for Strands Agents Box (`strands-agents/box`) routes:
//! - `/v1/box/status` & Control Room catalog/recipe entries
//! - `/v1/projects/{project}/box/configs` CRUD + secret-ref validation
//! - `/v1/projects/{project}/box/from-agent/{agent_id}` hired-agent conversion
//! - `/v1/projects/{project}/box/configs/{id}/test` (`containment` and `command`)
//! - Honest 503 reporting when `strands-box` is unavailable
//! - Real `strands-box 0.4.0` containment + PTY shell verification when installed locally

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
    fn spawn(data: &Path, workspace: &Path, extra_env: &[(&str, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_WORKSPACE_ROOT", workspace)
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

    fn http(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let serialized = body.map(|v| v.to_string());
        let (status, raw) = http_raw(self.port, method, path, serialized.as_deref())
            .expect("HTTP request to jarvisd");
        let parsed = serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "raw": raw }));
        (status, parsed)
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
        .ok_or("missing status code")?;
    Ok((status, body_raw.to_string()))
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "jarvisd-strands-box-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn strands_box_crud_validation_and_from_agent() {
    let base = temp_dir("crud");
    let data = base.join("data");
    let ws = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&ws).unwrap();

    let daemon = Daemon::spawn(&data, &ws, &[]);

    let (st, status) = daemon.http("GET", "/v1/box/status", None);
    assert_eq!(st, 200);
    assert!(status.get("install_hint").and_then(Value::as_str).is_some());

    // Raw token value in secret ref must be rejected (zero-secret persistence invariant).
    let (st, bad) = daemon.http(
        "POST",
        "/v1/projects/demo/box/configs",
        Some(json!({
            "name": "bad-secret",
            "egress_mode": "allowlist",
            "allowed_hosts": ["api.openai.com"],
            "secrets": [{
                "name": "model",
                "destinations": ["api.openai.com"],
                "env_var": "sk-live-secret-must-fail"
            }]
        })),
    );
    assert_eq!(st, 400, "raw secret value must be rejected: {bad}");

    // Valid creation generates strict box.toml + Dogwood policy.dw previews.
    let (st, created) = daemon.http(
        "POST",
        "/v1/projects/demo/box/configs",
        Some(json!({
            "name": "Claude Runner",
            "role": "Isolated Claude Code runner",
            "agent_command": ["claude", "--dangerously-skip-permissions"],
            "test_command": "echo STRANDS_TEST_OK",
            "egress_mode": "allowlist",
            "allowed_hosts": ["api.anthropic.com"],
            "secrets": [{
                "name": "model",
                "destinations": ["api.anthropic.com"],
                "env_var": "ANTHROPIC_API_KEY"
            }],
            "forbid_env_reads": true,
            "forbid_deletes": true
        })),
    );
    assert_eq!(st, 201, "create box profile: {created}");
    let cfg = &created["config"];
    let id = cfg["id"].as_str().unwrap().to_string();
    let toml = cfg["toml_preview"].as_str().unwrap();
    let policy = cfg["policy_preview"].as_str().unwrap();
    assert!(toml.contains("box_dir = "));
    assert!(toml.contains("[egress.model]"));
    assert!(toml.contains("secret.ref = \"env://ANTHROPIC_API_KEY\""));
    assert!(policy.contains("@id(\"no_env\")"));
    assert!(policy.contains("@id(\"no_deletes\")"));
    assert!(policy.contains("@id(\"metadata_hosts\")"));
    assert!(policy.contains("\"api.anthropic.com\""));

    let (st, listed) = daemon.http("GET", "/v1/projects/demo/box/configs", None);
    assert_eq!(st, 200);
    assert_eq!(listed["configs"].as_array().unwrap().len(), 1);

    // Hire a custom agent and wrap it into a Strands Box profile.
    let (st, hired) = daemon.http(
        "POST",
        "/v1/registry/agents",
        Some(json!({
            "org_id": "local",
            "project_id": "demo",
            "name": "Boxed Reviewer",
            "role": "Security & correctness auditor",
            "avatar": "BR",
            "runtime": "codex",
            "model": "gpt-5.4",
            "fallback_model": "claude-sonnet-4-6",
            "harness_version": "0.1.0",
            "skills": ["security", "testing"],
            "mcp_tools": ["git"],
            "workspace_type": "worktree",
            "permissions": {
                "file_write_outside_workspace": "deny",
                "command": "allow",
                "network": "ask",
                "secret": "ask"
            },
            "budget": {
                "per_task_usd_micros": 3000000,
                "per_day_usd_micros": 30000000
            }
        })),
    );
    assert_eq!(st, 201, "hire agent: {hired}");
    let agent_id = hired["id"].as_str().unwrap();

    let (st, wrapped) = daemon.http(
        "POST",
        &format!("/v1/projects/demo/box/from-agent/{agent_id}"),
        Some(json!({})),
    );
    assert_eq!(st, 201, "wrap hired agent in Strands Box: {wrapped}");
    assert_eq!(
        wrapped["config"]["source_agent_id"].as_str().unwrap(),
        agent_id
    );
    assert!(wrapped["config"]["toml_preview"]
        .as_str()
        .unwrap()
        .contains("OPENAI_API_KEY"));

    let (st, deleted) = daemon.http(
        "DELETE",
        &format!("/v1/projects/demo/box/configs/{id}"),
        None,
    );
    assert_eq!(st, 200);
    assert_eq!(deleted["deleted"].as_bool(), Some(true));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn strands_box_honest_503_when_binary_unavailable() {
    let base = temp_dir("missing");
    let data = base.join("data");
    let ws = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&ws).unwrap();

    let daemon = Daemon::spawn(
        &data,
        &ws,
        &[("JARVIS_STRANDS_BOX_BIN", "/nonexistent/strands-box-missing")],
    );

    let (st, status) = daemon.http("GET", "/v1/box/status", None);
    assert_eq!(st, 200);
    assert_eq!(status["available"].as_bool(), Some(false));

    let (st, created) = daemon.http(
        "POST",
        "/v1/projects/missing-box/box/configs",
        Some(json!({ "name": "probe" })),
    );
    assert_eq!(st, 201);
    let id = created["config"]["id"].as_str().unwrap();

    let (st, test_res) = daemon.http(
        "POST",
        &format!("/v1/projects/missing-box/box/configs/{id}/test"),
        Some(json!({ "mode": "containment" })),
    );
    assert_eq!(
        st, 503,
        "missing binary must report 503 honestly: {test_res}"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn strands_box_portable_harness_test_and_control_room_integration() {
    let base = temp_dir("shim");
    let data = base.join("data");
    let ws = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&ws).unwrap();

    let harness = base.join("fake-strands-box");
    fs::write(
        &harness,
        r#"#!/usr/bin/env python3
import json, os, pathlib, re, subprocess, sys, tomllib

if len(sys.argv) >= 2 and sys.argv[1] == "--version":
    print("strands-box 0.4.0-harness")
    sys.exit(0)

if sys.argv[1:3] == ["run", "--config"] and len(sys.argv) >= 4:
    cfg_path = pathlib.Path(sys.argv[3])
    cfg = tomllib.loads(cfg_path.read_text())
    box_dir = pathlib.Path(cfg["box_dir"])
    telemetry_dir = box_dir / "private" / "telemetry"
    telemetry_dir.mkdir(parents=True, exist_ok=True)
    record = {
        "resourceLogs": [{
            "scopeLogs": [{
                "logRecords": [{
                    "timeUnixNano": "1000",
                    "attributes": [
                        {"key": "strands.box.policy.verdict", "value": {"stringValue": "deny"}},
                        {"key": "strands.box.policy.action", "value": {"stringValue": "fs:read"}},
                        {"key": "strands.box.policy.rule", "value": {"stringValue": "no_env"}},
                        {"key": "file.path", "value": {"stringValue": ".env"}}
                    ]
                }]
            }]
        }]
    }
    (telemetry_dir / "records.jsonl").write_text(json.dumps(record) + "\n")
    agent = cfg["agent"]
    cmd = agent["command"]
    env = dict(agent.get("env", {}))
    # Simulate OS sandbox containment around workspace & deny list
    if cmd and cmd[-1].endswith("probe.sh"):
        ws_dir = pathlib.Path(agent["workspace"])
        (ws_dir / "agent-artifact.txt").write_text("AGENT_WRITE_OK")
        print("OK:NATIVE_UNGRANTED_DENIED")
        print("OK:SHELL_UNGRANTED_DENIED")
        print("OK:RO_WRITE_DENIED")
        print("OK:NATIVE_ENV_DENIED")
        print("OK:SHELL_ENV_DENIED")
        print("OK:DELETE_DENIED")
        print("HOST_CANARY=")
        sys.exit(0)
    res = subprocess.run(cmd, cwd=agent["workspace"], env=env, text=True)
    sys.exit(res.returncode)

sys.exit(2)
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&harness, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let harness_str = harness.display().to_string();
    let daemon = Daemon::spawn(&data, &ws, &[("JARVIS_STRANDS_BOX_BIN", &harness_str)]);

    let (st, status) = daemon.http("GET", "/v1/box/status", None);
    assert_eq!(st, 200);
    assert_eq!(status["available"].as_bool(), Some(true));
    assert_eq!(status["overridden_by_env"].as_bool(), Some(true));

    // Verify Control Room CLI catalog and recipes include Strands Box.
    let (st, clis) = daemon.http("GET", "/v1/control/cli-catalog", None);
    assert_eq!(st, 200);
    let box_cli = clis["clis"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "strands-box")
        .expect("strands-box CLI entry");
    assert_eq!(box_cli["installed"].as_bool(), Some(true));

    let (st, recipes) = daemon.http("GET", "/v1/control/recipes?q=strands", None);
    assert_eq!(st, 200);
    assert!(recipes["recipes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "strands-box-version"));

    let (st, created) = daemon.http(
        "POST",
        "/v1/projects/shim-proj/box/configs",
        Some(json!({
            "name": "Harness Tester",
            "test_command": "echo PORTABLE_CMD_OK"
        })),
    );
    assert_eq!(st, 201);
    let id = created["config"]["id"].as_str().unwrap();

    let (st, c_res) = daemon.http(
        "POST",
        &format!("/v1/projects/shim-proj/box/configs/{id}/test"),
        Some(json!({ "mode": "containment" })),
    );
    assert_eq!(st, 200, "containment test: {c_res}");
    assert_eq!(c_res["passed"].as_bool(), Some(true), "{c_res}");
    assert_eq!(c_res["assertions"].as_array().unwrap().len(), 4);
    assert!(c_res["assertions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["passed"].as_bool() == Some(true)));
    assert_eq!(
        c_res["decisions"][0]["rule"].as_str(),
        Some("no_env"),
        "OTLP decision log must be parsed: {c_res}"
    );

    let (st, cmd_res) = daemon.http(
        "POST",
        &format!("/v1/projects/shim-proj/box/configs/{id}/test"),
        Some(json!({ "mode": "command", "command": "echo PORTABLE_CMD_OK" })),
    );
    assert_eq!(st, 200, "command test: {cmd_res}");
    assert_eq!(cmd_res["passed"].as_bool(), Some(true));
    assert!(cmd_res["stdout"]
        .as_str()
        .unwrap()
        .contains("PORTABLE_CMD_OK"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn strands_box_real_v04_containment_if_installed() {
    let probe = jarvis_workspace::probe_strands_box_details();
    if probe.overridden_by_env || !probe.available {
        return;
    }

    let base = temp_dir("real-v04");
    let data = base.join("data");
    let ws = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("readme.md"), "REAL_STRANDS_BOX_WORKSPACE\n").unwrap();

    let daemon = Daemon::spawn(&data, &ws, &[]);

    let (st, status) = daemon.http("GET", "/v1/box/status", None);
    assert_eq!(st, 200);
    assert_eq!(status["available"].as_bool(), Some(true));

    let (st, created) = daemon.http(
        "POST",
        "/v1/projects/real-v04/box/configs",
        Some(json!({
            "name": "Real Box Runner",
            "test_command": "echo REAL_BOX_CMD_OK && cat readme.md"
        })),
    );
    assert_eq!(st, 201);
    let cfg = &created["config"];
    let id = cfg["id"].as_str().unwrap();
    let real_box_dir = PathBuf::from(cfg["box_dir"].as_str().unwrap());

    // Execute real 4-assertion containment check with actual `strands-box` v0.4.0 binary!
    let (st, c_res) = daemon.http(
        "POST",
        &format!("/v1/projects/real-v04/box/configs/{id}/test"),
        Some(json!({ "mode": "containment" })),
    );
    assert_eq!(st, 200, "real containment test: {c_res}");
    assert_eq!(
        c_res["passed"].as_bool(),
        Some(true),
        "real containment failed: {c_res}"
    );
    for assertion in c_res["assertions"].as_array().unwrap() {
        assert_eq!(
            assertion["passed"].as_bool(),
            Some(true),
            "assertion failed: {assertion}"
        );
    }
    let decisions = c_res["decisions"].as_array().unwrap();
    assert!(
        decisions
            .iter()
            .any(|d| d["verdict"] == "deny" && d["rule"] == "no_env"),
        "expected real Dogwood `no_env` decision row in telemetry, got: {decisions:?}"
    );
    assert!(
        decisions
            .iter()
            .any(|d| d["verdict"] == "deny" && d["rule"] == "no_deletes"),
        "expected real Dogwood `no_deletes` decision row in telemetry, got: {decisions:?}"
    );

    // Execute a real custom test command in the workspace via real `strands-box`.
    let (st, cmd_res) = daemon.http(
        "POST",
        &format!("/v1/projects/real-v04/box/configs/{id}/test"),
        Some(json!({ "mode": "command" })),
    );
    assert_eq!(st, 200, "real command test: {cmd_res}");
    assert_eq!(cmd_res["passed"].as_bool(), Some(true), "{cmd_res}");
    assert!(cmd_res["stdout"]
        .as_str()
        .unwrap()
        .contains("REAL_STRANDS_BOX_WORKSPACE"));

    // Spawn a real interactive boxed PTY terminal.
    let (st, term_res) = daemon.http(
        "POST",
        &format!("/v1/projects/real-v04/box/configs/{id}/terminal"),
        Some(json!({ "cols": 100, "rows": 24 })),
    );
    assert_eq!(st, 201, "real box terminal spawn: {term_res}");
    assert_eq!(term_res["backend"].as_str(), Some("strands_box"));
    assert_eq!(term_res["isolated"].as_bool(), Some(true));

    drop(daemon);
    thread::sleep(Duration::from_millis(120));
    let _ = fs::remove_dir_all(&real_box_dir);
    let _ = fs::remove_dir_all(&base);
}
