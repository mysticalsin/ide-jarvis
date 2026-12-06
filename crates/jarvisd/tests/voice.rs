//! MOCK voice channel: board announcements and control readback.
//!
//! The daemon process is real. The channel does not open an audio session and
//! does not append events.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

const LOG: &str = concat!(
    r#"{"id":"v1","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"idea_captured","title":"PTY pool"}}"#,
    "\n",
    r#"{"id":"v2","seq":2,"ts_ms":2,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"spec_approved","spec_ref":"openspec/changes/pty-pool","size":"m"}}"#,
    "\n",
    r#"{"id":"v3","seq":3,"ts_ms":3,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"task_ready"}}"#,
    "\n",
    r#"{"id":"v4","seq":4,"ts_ms":4,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_started","family":"anthropic","workspace":{"kind":"worktree","path":"/wt/x"},"branch":"jarvis/x"}}"#,
    "\n",
    r#"{"id":"v5","seq":5,"ts_ms":5,"org_id":"amaris","project_id":"voice","card_id":"pty-pool","agent_id":"devon-2","kind":{"type":"agent_needs_input","reason":"permission: run docker compose up"}}"#,
    "\n",
);

struct Daemon {
    child: std::process::Child,
    port: u16,
    data: PathBuf,
}

impl Daemon {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let data = std::env::temp_dir().join(format!("jarvis-voice-{port}"));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&data)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let daemon = Self { child, port, data };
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
        let _ = fs::remove_dir_all(&self.data);
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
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

fn json_body(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|err| panic!("{err}: {raw}"))
}

fn lane_of(board: &Value, card_id: &str) -> String {
    for lane in board["lanes"].as_array().expect("lanes") {
        for card in lane["cards"].as_array().expect("cards") {
            if card["id"] == card_id {
                return lane["lane"].as_str().expect("lane").to_owned();
            }
        }
    }
    panic!("missing {card_id} in {board}");
}

/// GET /v1/voice is MOCK, not live, and refuses the retired native-audio model.
#[test]
fn voice_status_is_mock_and_retired_model_is_rejected() {
    let daemon = Daemon::spawn();
    let (status, raw) = daemon.http("GET", "/v1/voice", None);
    assert_eq!(status, 200, "{raw}");
    let body = json_body(&raw);
    assert_eq!(body["label"], "MOCK");
    assert_eq!(body["live"], false);
    assert_eq!(body["pipeline"], "local");
    assert_eq!(body["model"], "whisperkit+kokoro");
    assert_eq!(body["audio_leaves_machine"], false);

    let (status, raw) = daemon.http(
        "GET",
        "/v1/voice?pipeline=speech_to_speech&model=gemini-live-2.5-flash-native-audio",
        None,
    );
    assert_eq!(status, 400, "{raw}");
    assert!(raw.contains("gemini-live-2.5-flash-native-audio"), "{raw}");

    let (status, raw) = daemon.http(
        "GET",
        "/v1/voice?pipeline=speech_to_speech&model=gpt-realtime-2",
        None,
    );
    assert_eq!(status, 200, "{raw}");
    let body = json_body(&raw);
    assert_eq!(body["live"], false);
    assert_eq!(body["label"], "MOCK");
    assert_eq!(body["model"], "gpt-realtime-2");
    assert_eq!(body["audio_leaves_machine"], true);
}

/// A spoken approval and a spoken merge leave the board projection unchanged.
#[test]
fn voice_hooks_read_the_board_and_do_not_append_events() {
    let daemon = Daemon::spawn();
    let (status, raw) = daemon.http("POST", "/v1/projects/voice/import", Some(LOG));
    assert_eq!(status, 200, "{raw}");

    let (status, raw) = daemon.http("GET", "/v1/projects/voice/board", None);
    assert_eq!(status, 200, "{raw}");
    let before = json_body(&raw);
    assert_eq!(lane_of(&before, "pty-pool"), "needs_you");
    let rejected = before["rejected"].as_array().expect("rejected").len();

    let (status, raw) = daemon.http("GET", "/v1/projects/voice/voice", None);
    assert_eq!(status, 200, "{raw}");
    let voice = json_body(&raw);
    assert_eq!(voice["label"], "MOCK");
    assert_eq!(voice["live"], false);
    assert_eq!(voice["hook"], "board");
    let sentence = voice["announcements"][0].as_str().expect("announcement");
    assert_eq!(
        sentence,
        "Card PTY pool, agent devon-2, is asking: permission: run docker compose up."
    );
    assert!(voice["transcript"]
        .as_array()
        .expect("transcript")
        .iter()
        .all(|line| line["label"] == "MOCK"));

    let (status, raw) = daemon.http(
        "POST",
        "/v1/projects/voice/voice",
        Some(r#"{"text":"Jarvis, what needs me?"}"#),
    );
    assert_eq!(status, 200, "{raw}");
    let listed = json_body(&raw);
    assert_eq!(listed["executed"], false);
    assert_eq!(listed["live"], false);
    assert_eq!(listed["hook"], "board");
    assert_eq!(listed["hear"]["kind"]["type"], "listed");
    assert!(listed["hear"]["kind"]["sentences"][0]
        .as_str()
        .expect("sentence")
        .contains("devon-2"));

    let (status, raw) = daemon.http(
        "POST",
        "/v1/projects/voice/voice",
        Some(r#"{"text":"approve the docker request on PTY pool"}"#),
    );
    assert_eq!(status, 200, "{raw}");
    let readback = json_body(&raw);
    assert_eq!(readback["executed"], false);
    assert_eq!(readback["hook"], "control");
    assert_eq!(readback["hear"]["kind"]["type"], "confirmation_required");
    assert_eq!(readback["hear"]["kind"]["command_id"], "board.answer");
    assert!(readback["pending"]["readback"]
        .as_str()
        .expect("readback")
        .contains("Approve"));
    assert!(readback["pending"]["readback"]
        .as_str()
        .unwrap()
        .contains("pty-pool"));

    let (status, raw) = daemon.http("GET", "/v1/projects/voice/board", None);
    let mid = json_body(&raw);
    assert_eq!(status, 200);
    assert_eq!(lane_of(&mid, "pty-pool"), "needs_you");

    let (status, raw) = daemon.http(
        "POST",
        "/v1/projects/voice/voice",
        Some(r#"{"text":"yes"}"#),
    );
    assert_eq!(status, 200, "{raw}");
    let confirmed = json_body(&raw);
    assert_eq!(confirmed["executed"], false);
    assert_eq!(confirmed["hear"]["kind"]["type"], "recorded");
    assert!(confirmed["hear"]["kind"]["detail"]
        .as_str()
        .unwrap()
        .contains("The board was not changed."));

    let (status, raw) = daemon.http(
        "POST",
        "/v1/projects/voice/voice",
        Some(r#"{"text":"merge pty-pool"}"#),
    );
    assert_eq!(status, 200, "{raw}");
    assert_eq!(
        json_body(&raw)["hear"]["kind"]["type"],
        "confirmation_required"
    );
    let (status, raw) = daemon.http(
        "POST",
        "/v1/projects/voice/voice",
        Some(r#"{"text":"confirm"}"#),
    );
    assert_eq!(status, 200, "{raw}");
    let merged = json_body(&raw);
    assert_eq!(merged["executed"], false);
    assert_eq!(merged["hear"]["kind"]["command_id"], "merge");
    assert!(merged["hear"]["kind"]["detail"]
        .as_str()
        .unwrap()
        .contains("The board was not changed."));

    let (status, raw) = daemon.http("GET", "/v1/projects/voice/board", None);
    assert_eq!(status, 200, "{raw}");
    let after = json_body(&raw);
    assert_eq!(lane_of(&after, "pty-pool"), "needs_you");
    assert_eq!(
        after["rejected"].as_array().expect("rejected").len(),
        rejected
    );
    assert!(after["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|lane| lane["cards"].as_array().unwrap())
        .all(|card| card["merge_approved_by"].is_null()));

    let (status, raw) = daemon.http("POST", "/v1/projects/voice/voice", Some(r#"{"text":"  "}"#));
    assert_eq!(status, 400, "{raw}");
}
