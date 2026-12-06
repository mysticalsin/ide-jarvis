//! Daemon surface for the Stage 2 settings page.
//!
//! `GET /v1/settings` lists the sections. `POST /v1/settings/voice` resolves a
//! pipeline and does not append an event.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_rbac::ENTERPRISE_RBAC_ENV;
use jarvis_settings::SECTION_IDS;
use jarvis_store::EventStore;
use jarvis_voice::{
    CASCADE_MODEL, ELEVEN_AGENTS, GEMINI_3_8_LIVE, GPT_REALTIME_2, LOCAL_MODEL,
    RETIRED_GEMINI_LIVE_NATIVE_AUDIO,
};
use serde_json::Value;

/// GET /v1/settings lists the Stage 2 sections, and POST /v1/settings/voice resolves the three pipelines, rejects the retired model, and writes no event.
#[test]
fn get_v1_settings_lists_stage2_sections_and_voice_preview_writes_no_event() {
    let data = temp_dir("settings");
    let port = ephemeral_port();
    let daemon = Daemon::spawn(&data, port, None);
    daemon.wait_until_accepting(port);

    let (status, headers, body) = http(port, "GET", "/v1/settings", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    let doc: Value = serde_json::from_str(&body).expect("settings json");
    assert_eq!(doc["stage"], "2");
    assert_eq!(doc["persisted"], false);
    assert_eq!(doc["writes_events"], false);
    let ids: Vec<&str> = doc["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|section| section["id"].as_str().expect("id"))
        .collect();
    assert_eq!(ids, SECTION_IDS);
    assert_eq!(control(&doc, "enterprise", "mode")["value"], "single-org");
    assert_eq!(control(&doc, "enterprise", "mode")["source"], "daemon");
    assert_eq!(control(&doc, "enterprise", "migration")["value"], "1");
    assert_eq!(control(&doc, "voice", "pipeline")["source"], "mock");
    assert_eq!(control(&doc, "voice", "pipeline")["value"], "local");
    assert!(!body.contains("MOCK"));

    let local = post_voice(port, r#"{"pipeline":"local"}"#);
    assert_eq!(local["ok"], true);
    assert_eq!(local["persisted"], false);
    assert_eq!(local["writes_events"], false);
    assert_eq!(local["pipeline"], "local");
    assert_eq!(local["model"], LOCAL_MODEL);
    assert_eq!(local["audio_leaves_machine"], false);

    let cascade = post_voice(port, r#"{"pipeline":"cascade"}"#);
    assert_eq!(cascade["model"], CASCADE_MODEL);
    assert_eq!(cascade["audio_leaves_machine"], true);
    assert_eq!(cascade["persisted"], false);

    let realtime = post_voice(
        port,
        &format!(r#"{{"pipeline":"speech_to_speech","model":"{GPT_REALTIME_2}"}}"#),
    );
    assert_eq!(realtime["model"], GPT_REALTIME_2);
    let gemini = post_voice(
        port,
        &format!(r#"{{"pipeline":"speech_to_speech","model":"{GEMINI_3_8_LIVE}"}}"#),
    );
    assert_eq!(gemini["model"], GEMINI_3_8_LIVE);
    let eleven = post_voice(
        port,
        &format!(r#"{{"pipeline":"speech_to_speech","model":"{ELEVEN_AGENTS}"}}"#),
    );
    assert_eq!(eleven["model"], ELEVEN_AGENTS);
    assert_eq!(eleven["persisted"], false);
    assert_eq!(eleven["writes_events"], false);

    let (retired_status, _, retired_body) = http(
        port,
        "POST",
        "/v1/settings/voice",
        Some(&format!(
            r#"{{"pipeline":"speech_to_speech","model":"{RETIRED_GEMINI_LIVE_NATIVE_AUDIO}"}}"#
        )),
    );
    assert_eq!(retired_status, 400, "{retired_body}");
    let retired: Value = serde_json::from_str(&retired_body).expect("retired json");
    assert_eq!(retired["ok"], false);
    assert_eq!(retired["persisted"], false);
    assert_eq!(retired["writes_events"], false);
    assert!(retired["error"]
        .as_str()
        .unwrap_or("")
        .contains(RETIRED_GEMINI_LIVE_NATIVE_AUDIO));

    let (unknown_status, _, unknown_body) = http(
        port,
        "POST",
        "/v1/settings/voice",
        Some(r#"{"pipeline":"local","api_key":"not-a-real-secret"}"#),
    );
    assert_eq!(unknown_status, 400, "{unknown_body}");
    assert!(!unknown_body.contains("not-a-real-secret"));
    let unknown: Value = serde_json::from_str(&unknown_body).expect("unknown json");
    assert_eq!(unknown["persisted"], false);
    assert_eq!(unknown["writes_events"], false);

    drop(daemon);
    let store = EventStore::open(data.join("events.sqlite")).expect("event log");
    assert!(
        store.card_ids().expect("card ids").is_empty(),
        "settings routes appended an event"
    );
}

/// Given JARVIS_ENTERPRISE_RBAC=1, GET /v1/settings reports multi-org from the daemon.
#[test]
fn get_v1_settings_reports_multi_org_when_the_enterprise_flag_is_on() {
    let data = temp_dir("settings-multi");
    let port = ephemeral_port();
    let daemon = Daemon::spawn(&data, port, Some("1"));
    daemon.wait_until_accepting(port);
    let (status, _, body) = http(port, "GET", "/v1/settings", None);
    assert_eq!(status, 200, "{body}");
    let doc: Value = serde_json::from_str(&body).expect("settings json");
    assert_eq!(control(&doc, "enterprise", "mode")["value"], "multi-org");
    assert_eq!(control(&doc, "enterprise", "mode")["source"], "daemon");
    assert_eq!(
        control(&doc, "enterprise", "multi_org_rbac")["value"],
        "true"
    );
    drop(daemon);
}

fn post_voice(port: u16, body: &str) -> Value {
    let (status, _, response) = http(port, "POST", "/v1/settings/voice", Some(body));
    assert_eq!(status, 200, "{response}");
    serde_json::from_str(&response).expect("voice json")
}

fn control<'a>(doc: &'a Value, section: &str, id: &str) -> &'a Value {
    doc["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .find(|item| item["id"] == section)
        .unwrap_or_else(|| panic!("missing {section}"))["controls"]
        .as_array()
        .expect("controls")
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("missing {section}.{id}"))
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data: &Path, port: u16, enterprise_flag: Option<&str>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args([
                "--port",
                &port.to_string(),
                "--data-dir",
                &data.display().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove(ENTERPRISE_RBAC_ENV);
        if let Some(value) = enterprise_flag {
            command.env(ENTERPRISE_RBAC_ENV, value);
        }
        let mut child = command.spawn().expect("spawn jarvisd");
        let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
        let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
        Self {
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_accepting(&self, port: u16) {
        let start = Instant::now();
        loop {
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return;
            }
            if start.elapsed() > Duration::from_secs(8) {
                panic!("jarvisd did not listen on 127.0.0.1:{port}");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Ok(Some(_)) => {
                    let _ = child.wait();
                }
                Err(_) => {}
            }
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvisd-settings-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn ephemeral_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String, String) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("read timeout");
    let payload = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(request.as_bytes()).expect("write");
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(err) => panic!("read: {err}"),
        }
    }
    parse_http(&raw)
}

fn parse_http(raw: &[u8]) -> (u16, String, String) {
    let text = String::from_utf8(raw.to_vec()).expect("utf8");
    let (head, rest) = text.split_once("\r\n\r\n").expect("headers");
    let code = head
        .lines()
        .next()
        .expect("status")
        .split_whitespace()
        .nth(1)
        .expect("code")
        .parse()
        .expect("code number");
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        String::from_utf8(bytes[..len.min(bytes.len())].to_vec()).expect("body")
    } else {
        rest.to_owned()
    };
    (code, head.to_owned(), body)
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}
