//! HTTP acceptance tests for the plugin runtime registry.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
}

impl Daemon {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(std::env::temp_dir().join(format!("jarvis-registry-{port}")))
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

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let (code, text) = http(self.port, method, path, body).unwrap();
        let value = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|err| panic!("{err}: {text}"))
        };
        (code, value)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut stream =
        std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|err| err.to_string())?;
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

/// FR-12.5 over HTTP: enable before admin approval is refused.
#[test]
fn fr_12_5_enable_before_admin_approval_is_refused() {
    let daemon = Daemon::spawn();
    let install = json!({ "source": "catalog", "id": "local-mcp" }).to_string();
    let (code, entry) = daemon.http("POST", "/v1/registry/install", Some(&install));
    assert_eq!(code, 201, "{entry}");
    assert_eq!(entry["enabled"], false);
    assert_eq!(entry["approval"]["state"], "pending");
    assert_eq!(entry["health"]["status"], "not_run");

    let (code, refused) = daemon.http("POST", "/v1/registry/local-mcp/enable", None);
    assert_eq!(code, 409, "{refused}");
    assert_eq!(refused["error"], "needs_admin_approval");

    let unnamed = json!({ "decision": "approve", "by": " " }).to_string();
    let (code, body) = daemon.http("POST", "/v1/registry/local-mcp/approval", Some(&unnamed));
    assert_eq!(code, 400, "{body}");
    assert_eq!(body["error"], "admin_required");

    let deny = json!({ "decision": "deny", "by": "owner" }).to_string();
    let (code, body) = daemon.http("POST", "/v1/registry/local-mcp/approval", Some(&deny));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["approval"]["state"], "denied");
    let (code, refused) = daemon.http("POST", "/v1/registry/local-mcp/enable", None);
    assert_eq!(code, 409, "{refused}");

    let approve = json!({ "decision": "approve", "by": "owner" }).to_string();
    let (code, body) = daemon.http("POST", "/v1/registry/local-mcp/approval", Some(&approve));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["approval"]["by"], "owner");

    let (code, enabled) = daemon.http("POST", "/v1/registry/local-mcp/enable", None);
    assert_eq!(code, 200, "{enabled}");
    assert_eq!(enabled["enabled"], true);

    let shell = json!({
        "source": "manifest",
        "manifest": {
            "id": "host-shell",
            "version": "0.1.0",
            "kind": "plugin",
            "title": "Host shell",
            "summary": "Asks to run a shell on the host.",
            "compatibility": "jarvis >=0.1.0",
            "permissions": [{ "capability": "shell_on_host" }],
            "config_schema": {},
            "secrets": [],
            "health_check": "shell-health",
            "install_hook": "shell-install",
            "remove_hook": "shell-remove"
        }
    })
    .to_string();
    let (code, entry) = daemon.http("POST", "/v1/registry/install", Some(&shell));
    assert_eq!(code, 201, "{entry}");
    assert_eq!(entry["enabled"], false);
    let (code, refused) = daemon.http("POST", "/v1/registry/host-shell/enable", None);
    assert_eq!(code, 409, "{refused}");
    assert_eq!(refused["error"], "needs_admin_approval");
}

/// FR-12.6 over HTTP: marketplace GET stays the same when the registry gains an entry.
#[test]
fn fr_12_6_marketplace_get_is_unchanged_when_the_runtime_registry_gains_an_entry() {
    let daemon = Daemon::spawn();
    let (code, before) = daemon.http("GET", "/v1/marketplace", None);
    assert_eq!(code, 200, "{before}");
    let (code, registry) = daemon.http("GET", "/v1/registry", None);
    assert_eq!(code, 200, "{registry}");
    assert_eq!(registry["entries"].as_array().unwrap().len(), 0);

    let install = json!({ "source": "catalog", "id": "workspace-notes" }).to_string();
    let (code, entry) = daemon.http("POST", "/v1/registry/install", Some(&install));
    assert_eq!(code, 201, "{entry}");
    assert_eq!(entry["enabled"], true);
    assert_eq!(entry["approval"]["state"], "not_required");

    let (code, after) = daemon.http("GET", "/v1/marketplace", None);
    assert_eq!(code, 200);
    assert_eq!(before, after, "marketplace changed after install");
    let (code, registry) = daemon.http("GET", "/v1/registry", None);
    assert_eq!(code, 200, "{registry}");
    assert_eq!(registry["entries"][0]["manifest"]["id"], "workspace-notes");
    assert_eq!(registry["hook_log"][0]["hook"], "notes-install");
    assert_eq!(registry["hook_log"][0]["action"], "install");

    let skill = json!({
        "source": "skill_md",
        "skill_md": "---\nname: review-helper\ndescription: A second skill.\n---\nNotes\n"
    })
    .to_string();
    let (code, entry) = daemon.http("POST", "/v1/registry/install", Some(&skill));
    assert_eq!(code, 201, "{entry}");
    assert_eq!(entry["manifest"]["kind"], "skill");
    assert_eq!(entry["manifest"]["id"], "review-helper");

    let (code, removed) = daemon.http("DELETE", "/v1/registry/workspace-notes", None);
    assert_eq!(code, 200, "{removed}");
    assert_eq!(removed["remove_hook"], "notes-remove");
    let (_, registry) = daemon.http("GET", "/v1/registry", None);
    let ids: Vec<_> = registry["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["manifest"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["review-helper"]);
    let (_, market) = daemon.http("GET", "/v1/marketplace", None);
    assert_eq!(market, before);
}

/// FR-12.3 and FR-12.1 over HTTP: MCP health, logs, and tool calls are MOCK and
/// start no process. Git and zip skill import install nothing. A skill library
/// binding is per user and project and does not execute.
#[test]
fn mcp_and_skill_runtime_stubs_are_labeled_mock_and_do_not_start_a_process() {
    let daemon = Daemon::spawn();
    let install = json!({ "source": "catalog", "id": "local-mcp" }).to_string();
    let (code, _) = daemon.http("POST", "/v1/registry/install", Some(&install));
    assert_eq!(code, 201);
    let (code, refused) = daemon.http("POST", "/v1/registry/local-mcp/health", None);
    assert_eq!(code, 409, "{refused}");
    assert_eq!(refused["error"], "not_enabled");

    let approve = json!({ "decision": "approve", "by": "owner" }).to_string();
    let (code, _) = daemon.http("POST", "/v1/registry/local-mcp/approval", Some(&approve));
    assert_eq!(code, 200);
    let (code, _) = daemon.http("POST", "/v1/registry/local-mcp/enable", None);
    assert_eq!(code, 200);

    let (code, health) = daemon.http("POST", "/v1/registry/local-mcp/health", None);
    assert_eq!(code, 200, "{health}");
    assert_eq!(health["label"], "MOCK");
    assert_eq!(health["status"], "mock");
    assert_eq!(health["process_started"], false);
    assert!(health["note"]
        .as_str()
        .unwrap()
        .contains("did not start a process"));

    let (code, logs) = daemon.http("GET", "/v1/registry/local-mcp/logs", None);
    assert_eq!(code, 200, "{logs}");
    assert_eq!(logs["label"], "MOCK");
    assert_eq!(logs["process_started"], false);
    let line = logs["lines"][0]["text"].as_str().unwrap();
    assert!(line.starts_with("MOCK "), "{line}");

    let tool = json!({ "tool": "ping" }).to_string();
    let (code, call) = daemon.http("POST", "/v1/registry/local-mcp/call", Some(&tool));
    assert_eq!(code, 200, "{call}");
    assert_eq!(call["label"], "MOCK");
    assert_eq!(call["process_started"], false);
    assert!(call["note"].as_str().unwrap().contains("did not dispatch"));

    let shell = json!({ "tool": "rm -rf /" }).to_string();
    let (code, bad) = daemon.http("POST", "/v1/registry/local-mcp/call", Some(&shell));
    assert_eq!(code, 400, "{bad}");
    assert_eq!(bad["error"], "invalid_locator");

    let (code, registry) = daemon.http("GET", "/v1/registry", None);
    assert_eq!(code, 200, "{registry}");
    assert_eq!(registry["entries"][0]["health"]["status"], "mock");
    assert_eq!(registry["entries"][0]["health"]["process_started"], false);
    assert!(registry["mcp_logs"]["local-mcp"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("MOCK "));

    let git = json!({
        "user": "owner",
        "project": "jarvis",
        "source": "git",
        "locator": "https://example.com/skills.git"
    })
    .to_string();
    let (code, refused) = daemon.http("POST", "/v1/skills/import", Some(&git));
    assert_eq!(code, 409, "{refused}");
    assert_eq!(refused["error"], "git_not_fetched");
    assert!(refused["message"].as_str().unwrap().contains("MOCK"));
    assert!(refused["message"]
        .as_str()
        .unwrap()
        .contains("does not fetch"));

    let zip = json!({
        "user": "owner",
        "project": "jarvis",
        "source": "zip",
        "locator": "pack.zip"
    })
    .to_string();
    let (code, refused) = daemon.http("POST", "/v1/skills/import", Some(&zip));
    assert_eq!(code, 409, "{refused}");
    assert_eq!(refused["error"], "zip_not_unpacked");
    assert!(refused["message"]
        .as_str()
        .unwrap()
        .contains("does not unpack"));

    let skill = json!({
        "user": "owner",
        "project": "jarvis",
        "source": "skill_md",
        "skill_md": "---\nname: extra-skill\ndescription: A stub skill.\n---\nDo not run.\n"
    })
    .to_string();
    let (code, binding) = daemon.http("POST", "/v1/skills/import", Some(&skill));
    assert_eq!(code, 201, "{binding}");
    assert_eq!(binding["label"], "MOCK");
    assert_eq!(binding["executed"], false);
    assert!(binding["note"]
        .as_str()
        .unwrap()
        .contains("did not execute"));
    assert!(binding.get("body").is_none());

    let (code, library) = daemon.http("GET", "/v1/skills?user=owner&project=jarvis", None);
    assert_eq!(code, 200, "{library}");
    assert_eq!(library["entries"][0]["skill_id"], "extra-skill");
    let (code, other) = daemon.http("GET", "/v1/skills?user=other&project=jarvis", None);
    assert_eq!(code, 200, "{other}");
    assert_eq!(other["entries"].as_array().unwrap().len(), 0);

    let invoke = json!({ "user": "owner", "project": "jarvis" }).to_string();
    let (code, invoked) = daemon.http("POST", "/v1/skills/extra-skill/invoke", Some(&invoke));
    assert_eq!(code, 200, "{invoked}");
    assert_eq!(invoked["label"], "MOCK");
    assert_eq!(invoked["executed"], false);
    assert!(invoked["note"]
        .as_str()
        .unwrap()
        .contains("did not execute"));

    let (code, removed) = daemon.http(
        "DELETE",
        "/v1/skills/extra-skill?user=owner&project=jarvis",
        None,
    );
    assert_eq!(code, 200, "{removed}");
    assert_eq!(removed["label"], "MOCK");
    let (_, registry) = daemon.http("GET", "/v1/registry", None);
    let ids: Vec<_> = registry["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["manifest"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["local-mcp"]);
}
