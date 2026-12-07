//! Daemon surface for the M13 gateway scaffold.
//!
//! The running process labels the provider `MOCK` and the keychain `os`.
//! A call is not sent when the OS keychain has no secret for the slot.
//! A reached budget appends `agent_needs_input` and the board moves the card.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jarvis_events::EventKind;
use jarvis_gateway::{Keychain, KeychainError, OsKeychain, Secret};
use jarvis_store::EventStore;
use serde_json::{json, Value};

#[test]
fn get_v1_gateway_labels_mock_and_omits_the_retired_voice_model() {
    let expected_keychain = OsKeychain::open().label();
    assert!(
        matches!(expected_keychain, "os" | "not_linked"),
        "unexpected keychain label: {expected_keychain}"
    );
    let daemon = Daemon::spawn_listening(None, None, None);
    let port = daemon.port;
    let (status, body) = http(port, "GET", "/v1/gateway", None);
    assert_eq!(status, 200, "{body}");
    let json: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(json["provider"], "MOCK");
    assert_eq!(json["keychain"], expected_keychain);
    assert_eq!(json["os_keychain"], expected_keychain);
    assert_ne!(json["keychain"], "MOCK");
    assert_eq!(json["privacy_enabled"], true);
    assert_eq!(json["phases"]["research"], "small");
    assert_eq!(json["phases"]["plan"], "frontier");
    assert_eq!(json["phases"]["escalation"], "frontier");
    assert_eq!(json["phases"]["build"], "mid");
    assert_eq!(json["models"]["small"], "config-small");
    assert_eq!(json["models"]["mid"], "config-mid");
    assert_eq!(json["models"]["frontier"], "config-frontier");
    assert_eq!(json["direct"]["kind"], "byo_api_key");
    assert_eq!(json["cli"]["claude-code"]["kind"], "subscription");
    assert_eq!(json["cli"]["codex"]["kind"], "subscription");
    let voice = json["voice"]["speech_to_speech"]
        .as_array()
        .expect("speech_to_speech");
    let ids: Vec<&str> = voice.iter().filter_map(Value::as_str).collect();
    assert_eq!(
        ids,
        [
            "gpt-realtime-2",
            "gemini-3.8-live",
            "elevenlabs-elevenagents"
        ]
    );
    assert!(
        !body.contains("gemini-live-2.5-flash-native-audio"),
        "{body}"
    );

    let (status, usage) = http(port, "GET", "/v1/gateway/usage", None);
    assert_eq!(status, 200, "{usage}");
    let usage: Value = serde_json::from_str(&usage).expect("usage json");
    assert_eq!(usage["provider"], "MOCK");
    assert_eq!(usage["cost_source"], "provider_reported");
    assert_eq!(usage["total"]["calls"], 0);
    assert_eq!(usage["total"]["usd_micros"], 0);

    let prompt_key = "sk-promptkeyvalue123456";
    let payload = format!(
        r#"{{"call_id":"c1","org_id":"o","project_id":"p","card_id":"card","agent_id":"a","day":"2026-12-06","phase":"research","mode":"direct","prompt":"Tell Northwind the key is {prompt_key}"}}"#
    );
    let (status, denied) = http(port, "POST", "/v1/gateway/calls", Some(&payload));
    assert_eq!(status, 424, "{denied}");
    let denied: Value =
        serde_json::from_str(&denied).unwrap_or_else(|err| panic!("{err}: {denied}"));
    assert_eq!(denied["provider"], "MOCK");
    assert_eq!(denied["sent"], false);
    assert_eq!(denied["error"], "credential_missing");
    assert_eq!(denied["keychain"], expected_keychain);
    assert_ne!(denied["keychain"], "MOCK");
    assert_eq!(denied["slot"], "byo:default");
    assert!(!denied.to_string().contains(prompt_key));
    assert!(!denied.to_string().contains("Northwind"));

    let (status, log) = http(port, "GET", "/v1/gateway/log", None);
    assert_eq!(status, 200, "{log}");
    let log: Value = serde_json::from_str(&log).expect("log json");
    assert_eq!(log["provider"], "MOCK");
    assert_eq!(log["entries"].as_array().map(Vec::len), Some(0));
}

/// FR-13.5 The daemon reads a secret the test stored in the OS keychain.
/// The in-memory MOCK keychain is not on this path: a fresh process still
/// finds the secret and sends the call. When the container lacks kernel
/// keyrings (`not_linked`), the daemon must fail closed with 424 rather than
/// falling back to an in-memory store.
#[test]
fn fr_13_5_daemon_reads_a_secret_stored_in_the_os_keychain() {
    let slot = "byo:daemon-fr135";
    let secret = Secret::new("sk-daemon-os-keychain-value").expect("secret");
    let fingerprint_debug = format!("{secret:?}");
    assert_eq!(fingerprint_debug, "Secret([redacted])");
    let linked = OsKeychain::open().label() == "os";
    if linked {
        OsKeychain::open()
            .put(slot, secret)
            .expect("store the secret before the daemon starts");
    } else {
        assert!(matches!(
            OsKeychain::open().put(slot, secret),
            Err(KeychainError::NotLinked { .. })
        ));
    }

    let root = temp_dir("fr135");
    let config = root.join("gateway.json");
    fs::write(&config, gateway_config(slot, &[])).expect("config");
    let daemon = Daemon::spawn_listening(Some(root.join("data")), Some(config), None);
    let port = daemon.port;

    let (status, body) = http(port, "GET", "/v1/gateway", None);
    assert_eq!(status, 200, "{body}");
    let json: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(json["keychain"], if linked { "os" } else { "not_linked" });
    assert_eq!(json["provider"], "MOCK");
    assert_ne!(json["keychain"], "MOCK");

    let payload = call_body("c-os", "card-os", "hello from the os keychain");
    let (status, response) = http(port, "POST", "/v1/gateway/calls", Some(&payload));
    if linked {
        assert_eq!(status, 200, "{response}");
        let sent: Value = serde_json::from_str(&response).expect("sent json");
        assert_eq!(sent["sent"], true);
        assert_eq!(sent["credential_slot"], slot);
        assert_eq!(sent["provider"], "MOCK");
        assert!(!sent.to_string().contains("sk-daemon-os-keychain-value"));
    } else {
        assert_eq!(status, 424, "{response}");
        let denied: Value = serde_json::from_str(&response).expect("denied json");
        assert_eq!(denied["sent"], false);
        assert_eq!(denied["error"], "credential_missing");
        assert_eq!(denied["keychain"], "not_linked");
    }
}

/// FR-13.4 If a budget is reached, then the system shall stop new calls for
/// that scope and move affected cards to Needs you with the budget named.
#[test]
fn fr_13_4_budget_reached_appends_agent_needs_input_and_moves_the_cards_to_needs_you() {
    let slot = "byo:daemon-fr134";
    if OsKeychain::open().label() != "os" {
        assert!(matches!(
            OsKeychain::open().put(slot, Secret::new("sk-daemon-budget-value").expect("secret")),
            Err(KeychainError::NotLinked { .. })
        ));
        return;
    }
    OsKeychain::open()
        .put(slot, Secret::new("sk-daemon-budget-value").expect("secret"))
        .expect("store the secret");

    let root = temp_dir("fr134");
    let data = root.join("data");
    let config = root.join("gateway.json");
    fs::write(
        &config,
        gateway_config(slot, &[("project-daily", "project", "jarvis", 1000)]),
    )
    .expect("config");

    let mut daemon = Daemon::spawn_listening(Some(data.clone()), Some(config.clone()), Some(600));
    let port = daemon.port;

    let imported = http(
        port,
        "POST",
        "/v1/projects/jarvis/import",
        Some(&working_log(&["card-a", "card-b"])),
    );
    assert_eq!(imported.0, 200, "{}", imported.1);
    let imported: Value = serde_json::from_str(&imported.1).expect("import json");
    assert_eq!(imported["rejections"], 0, "{imported}");

    assert_eq!(lane(port, "card-a"), "working");
    assert_eq!(lane(port, "card-b"), "working");

    let (status, first) = http(
        port,
        "POST",
        "/v1/gateway/calls",
        Some(&call_body("c1", "card-a", "first build")),
    );
    assert_eq!(status, 200, "{first}");
    let first: Value = serde_json::from_str(&first).expect("first json");
    assert_eq!(first["needs_you"].as_array().map(Vec::len), Some(0));
    assert_eq!(first["events"].as_array().map(Vec::len), Some(0));
    assert_eq!(lane(port, "card-a"), "working");
    assert!(needs_input_events(&data, "card-a").is_empty());

    let (status, second) = http(
        port,
        "POST",
        "/v1/gateway/calls",
        Some(&call_body("c2", "card-a", "second build")),
    );
    assert_eq!(status, 200, "{second}");
    let second: Value = serde_json::from_str(&second).expect("second json");
    assert_eq!(second["usage"]["usd_micros"], 600);
    let reason = "budget: project-daily";
    assert!(
        second["needs_you"]
            .as_array()
            .expect("needs_you")
            .iter()
            .any(|item| item["card_id"] == "card-a" && item["reason"] == reason),
        "{second}"
    );
    let event_id = second["events"][0]["id"].as_str().expect("event id");
    assert_eq!(second["events"][0]["kind"]["type"], "agent_needs_input");
    assert_eq!(second["events"][0]["kind"]["reason"], reason);
    assert_eq!(second["events"][0]["card_id"], "card-a");
    assert_eq!(lane(port, "card-a"), "needs_you");
    assert_eq!(needs_input_reason(port, "card-a"), reason);
    let stored = needs_input_events(&data, "card-a");
    assert_eq!(stored, vec![(event_id.to_owned(), reason.to_owned())]);

    let (status, stopped) = http(
        port,
        "POST",
        "/v1/gateway/calls",
        Some(&call_body("c3", "card-b", "stopped build")),
    );
    assert_eq!(status, 409, "{stopped}");
    let stopped: Value = serde_json::from_str(&stopped).expect("stopped json");
    assert_eq!(stopped["error"], "budget_reached");
    assert_eq!(stopped["budget"], "project-daily");
    assert_eq!(stopped["sent"], false);
    assert!(
        stopped["needs_you"]
            .as_array()
            .expect("needs_you")
            .iter()
            .any(|item| item["card_id"] == "card-b" && item["reason"] == reason),
        "{stopped}"
    );
    let stopped_id = stopped["events"][0]["id"].as_str().expect("stopped event");
    assert_eq!(stopped["events"][0]["kind"]["reason"], reason);
    assert_eq!(lane(port, "card-b"), "needs_you");
    assert_eq!(needs_input_reason(port, "card-b"), reason);
    assert_eq!(
        needs_input_events(&data, "card-b"),
        vec![(stopped_id.to_owned(), reason.to_owned())]
    );
    assert_eq!(
        needs_input_events(&data, "card-a"),
        vec![(event_id.to_owned(), reason.to_owned())],
        "the card already in Needs you is not given a second event"
    );

    daemon.stop();
    let restarted = Daemon::spawn_listening(Some(data.clone()), Some(config), None);
    let port = restarted.port;
    assert_eq!(lane(port, "card-a"), "needs_you");
    assert_eq!(needs_input_reason(port, "card-a"), reason);
    assert_eq!(lane(port, "card-b"), "needs_you");
    assert_eq!(needs_input_reason(port, "card-b"), reason);
    assert_eq!(
        needs_input_events(&data, "card-a"),
        vec![(event_id.to_owned(), reason.to_owned())]
    );
}

#[derive(Clone)]
struct Spawn {
    port: u16,
    data_dir: Option<PathBuf>,
    config: Option<PathBuf>,
    mock_usd_micros: Option<u64>,
}

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(spec: Spawn) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command.arg("--port").arg(spec.port.to_string());
        if let Some(dir) = &spec.data_dir {
            fs::create_dir_all(dir).expect("data dir");
            command.arg("--data-dir").arg(dir);
        }
        match &spec.config {
            Some(path) => {
                command.env("JARVIS_GATEWAY_CONFIG", path);
            }
            None => {
                command.env_remove("JARVIS_GATEWAY_CONFIG");
            }
        }
        match spec.mock_usd_micros {
            Some(usd) => {
                command.env("JARVIS_GATEWAY_MOCK_USD_MICROS", usd.to_string());
            }
            None => {
                command.env_remove("JARVIS_GATEWAY_MOCK_USD_MICROS");
            }
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().expect("stdout"));
        let stderr = pipe(child.stderr.take().expect("stderr"));
        Self {
            port: spec.port,
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    /// Bind a free port. Parallel tests can lose the port between the probe
    /// bind and `jarvisd` claiming it, so a taken port is tried again.
    fn spawn_listening(
        data_dir: Option<PathBuf>,
        config: Option<PathBuf>,
        mock_usd_micros: Option<u64>,
    ) -> Self {
        let mut last = String::new();
        for attempt in 1..=8 {
            let mut daemon = Self::spawn(Spawn {
                port: ephemeral_port(),
                data_dir: data_dir.clone(),
                config: config.clone(),
                mock_usd_micros,
            });
            match daemon.wait_for_listen() {
                Ok(()) => return daemon,
                Err(detail) if detail.contains("in use") && attempt < 8 => last = detail,
                Err(detail) => panic!("jarvisd exited\n{detail}"),
            }
        }
        panic!("jarvisd could not bind a free port\n{last}");
    }

    fn stop(&mut self) {
        let _ = self.output();
    }

    fn wait_for_listen(&mut self) -> Result<(), String> {
        let start = Instant::now();
        let port = self.port;
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                return Err(format!("stdout:\n{stdout}\nstderr:\n{stderr}"));
            }
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(5) {
                let (stdout, stderr) = self.output();
                return Err(format!(
                    "did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}"
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().expect("stdout"))
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().expect("stderr"))
            .unwrap_or_default();
        (stdout, stderr)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

fn pipe(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let start = Instant::now();
    let mut last = String::from("not tried");
    while start.elapsed() < Duration::from_secs(5) {
        match http_once(port, method, path, body) {
            Ok(response) => return response,
            Err(err) => last = err,
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("HTTP {method} {path} failed: {last}");
}

fn http_once(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_secs(2),
    )
    .map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let body = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(err) => return Err(err.to_string()),
        }
    }
    let text = String::from_utf8(raw).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete response: {text}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("missing status: {head}"))?;
    Ok((code, rest.to_owned()))
}

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("jarvis-gateway-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn gateway_config(slot: &str, budgets: &[(&str, &str, &str, u64)]) -> String {
    let budgets: Vec<Value> = budgets
        .iter()
        .map(|(name, scope, scope_id, limit)| {
            json!({
                "name": name,
                "scope": scope,
                "scope_id": scope_id,
                "usd_micros_limit": limit,
            })
        })
        .collect();
    json!({
        "privacy_enabled": true,
        "clients": [],
        "phases": {
            "research": "small",
            "plan": "frontier",
            "escalation": "frontier",
            "build": "mid"
        },
        "tiers": {
            "small": { "model": "config-small" },
            "mid": { "model": "config-mid" },
            "frontier": { "model": "config-frontier" }
        },
        "routing": {
            "direct": { "kind": "byo_api_key", "slot": slot },
            "cli": {
                "claude-code": { "kind": "subscription", "slot": "claude-code" },
                "codex": { "kind": "subscription", "slot": "codex" }
            }
        },
        "voice": {
            "local": [],
            "cascade": ["elevenlabs-tts"],
            "speech_to_speech": ["gpt-realtime-2", "gemini-3.8-live", "elevenlabs-elevenagents"]
        },
        "budgets": budgets,
    })
    .to_string()
}

fn call_body(call_id: &str, card_id: &str, prompt: &str) -> String {
    json!({
        "call_id": call_id,
        "org_id": "amaris",
        "project_id": "jarvis",
        "card_id": card_id,
        "agent_id": "agent-1",
        "day": "2026-12-06",
        "phase": "build",
        "mode": "direct",
        "prompt": prompt,
    })
    .to_string()
}

fn working_log(cards: &[&str]) -> String {
    let mut lines = Vec::new();
    for card in cards {
        lines.push(event(
            card,
            1,
            "idea",
            json!({ "type": "idea_captured", "title": card }),
        ));
        lines.push(event(
            card,
            2,
            "spec",
            json!({ "type": "spec_approved", "spec_ref": "spec", "size": "s" }),
        ));
        lines.push(event(card, 3, "ready", json!({ "type": "task_ready" })));
        lines.push(event(
            card,
            4,
            "start",
            json!({
                "type": "agent_started",
                "family": "anthropic",
                "workspace": { "kind": "worktree", "path": format!("/tmp/{card}") },
                "branch": format!("jarvis/{card}"),
            }),
        ));
    }
    lines.join("\n")
}

fn event(card: &str, seq: u64, id: &str, kind: Value) -> String {
    json!({
        "id": format!("{card}-{id}"),
        "seq": seq,
        "ts_ms": seq,
        "org_id": "amaris",
        "project_id": "jarvis",
        "card_id": card,
        "kind": kind,
    })
    .to_string()
}

fn lane(port: u16, card_id: &str) -> String {
    card(port, card_id)["lane"]
        .as_str()
        .expect("lane")
        .to_owned()
}

fn needs_input_reason(port: u16, card_id: &str) -> String {
    card(port, card_id)["needs_input"]
        .as_str()
        .expect("needs_input")
        .to_owned()
}

fn card(port: u16, card_id: &str) -> Value {
    let (status, body) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{body}");
    let board: Value = serde_json::from_str(&body).expect("board json");
    for lane in board["lanes"].as_array().expect("lanes") {
        for card in lane["cards"].as_array().expect("cards") {
            if card["id"] == card_id {
                return card.clone();
            }
        }
    }
    panic!("card {card_id} missing from {body}");
}

fn needs_input_events(data: &Path, card_id: &str) -> Vec<(String, String)> {
    let store = EventStore::open(data.join("events.sqlite")).expect("open event log");
    store
        .read(card_id)
        .expect("read card")
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::AgentNeedsInput { reason } => Some((event.id, reason)),
            _ => None,
        })
        .collect()
}
