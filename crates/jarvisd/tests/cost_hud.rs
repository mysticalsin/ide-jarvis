//! FR-13.3 route. The daemon reads the usage ledger and does not invent figures.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jarvis_cost::{project, Ledger, UsageLine, LABEL};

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

    fn http(&self, method: &str, path: &str) -> (u16, String) {
        http(self.port, method, path, None).unwrap()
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
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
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

fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvisd-cost-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn usage(
    call_id: &str,
    card_id: &str,
    agent_id: &str,
    day: &str,
    input: u64,
    output: u64,
    micros: u64,
) -> UsageLine {
    UsageLine {
        label: LABEL.to_owned(),
        call_id: call_id.to_owned(),
        card_id: card_id.to_owned(),
        agent_id: agent_id.to_owned(),
        project_id: "jarvis".to_owned(),
        org_id: "amaris".to_owned(),
        day: day.to_owned(),
        input_tokens: input,
        output_tokens: output,
        cost_micros: micros,
    }
}

/// GET on a project with no ledger is MOCK, unmeasured, and has empty scopes.
#[test]
fn fr_13_3_get_cost_on_an_empty_project_is_mock_and_unmeasured() {
    let data = temp_dir("empty");
    let daemon = Daemon::spawn(&data);
    let (status, body) = daemon.http("GET", "/v1/projects/jarvis/cost");
    assert_eq!(status, 200, "{body}");
    let hud: jarvis_cost::CostHud = serde_json::from_str(&body).unwrap();
    assert_eq!(hud.label, LABEL);
    assert!(!hud.measured);
    assert!(hud.note.contains(LABEL));
    assert!(hud.scopes.call.is_empty());
    assert!(hud.scopes.card.is_empty());
    assert!(hud.scopes.agent.is_empty());
    assert!(hud.scopes.project.is_empty());
    assert!(hud.scopes.day.is_empty());
    assert!(!body.contains("\"measured\":true"));
}

/// Stored MOCK lines are projected per call, card, agent, project, and day.
#[test]
fn fr_13_3_get_cost_projects_mock_usage_lines() {
    let data = temp_dir("lines");
    let ledger = Ledger::open(&data, "jarvis").unwrap();
    ledger
        .append(&usage("call-a", "pty-pool", "devon", "2026-12-06", 3, 1, 7))
        .unwrap();
    ledger
        .append(&usage("call-b", "auth-fix", "vera", "2026-12-05", 4, 2, 9))
        .unwrap();
    let expected = project("jarvis", &ledger.read().unwrap()).unwrap();
    let daemon = Daemon::spawn(&data);
    let (status, body) = daemon.http("GET", "/v1/projects/jarvis/cost");
    assert_eq!(status, 200, "{body}");
    let hud: jarvis_cost::CostHud = serde_json::from_str(&body).unwrap();
    assert_eq!(hud, expected);
    assert!(!hud.measured);
    assert_eq!(hud.scopes.project[0].input_tokens, 7);
    assert_eq!(hud.scopes.project[0].output_tokens, 3);
    assert_eq!(hud.scopes.project[0].cost_micros, 16);
    assert_eq!(hud.scopes.card.len(), 2);
    assert_eq!(hud.scopes.agent.len(), 2);
    assert_eq!(hud.scopes.day.len(), 2);
    assert_eq!(hud.scopes.call.len(), 2);
}

/// A ledger that is not labeled MOCK is refused. The route does not return totals.
#[test]
fn fr_13_3_get_cost_refuses_a_ledger_that_is_not_mock() {
    let data = temp_dir("live");
    let ledger = Ledger::open(&data, "jarvis").unwrap();
    fs::create_dir_all(ledger.path().parent().unwrap()).unwrap();
    fs::write(
        ledger.path(),
        "{\"label\":\"live\",\"call_id\":\"call-live\",\"card_id\":\"pty-pool\",\"agent_id\":\"devon\",\"project_id\":\"jarvis\",\"org_id\":\"amaris\",\"day\":\"2026-12-06\",\"input_tokens\":100,\"output_tokens\":50,\"cost_micros\":999}\n",
    )
    .unwrap();
    let daemon = Daemon::spawn(&data);
    let (status, body) = daemon.http("GET", "/v1/projects/jarvis/cost");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains(LABEL), "{body}");
    assert!(!body.contains("\"measured\""));
    assert!(!body.contains("\"scopes\""));
    assert!(!body.contains("999"));
}
