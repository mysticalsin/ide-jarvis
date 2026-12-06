//! Daemon surface for the Stage 2 feature-flag stub.
//!
//! The binary is the real `jarvisd`. With no Stage 2 variable set, every
//! module is off. `1` marks one switch on and leaves the record a MOCK stub.
//! The route does not append board events, and it does not turn on enterprise
//! RBAC.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_flags::{module_env_names, MOCK_LABEL, OFF_ERROR, STAGE, STUB_NOTE, UNKNOWN_ERROR};
use jarvis_rbac::{DEFAULT_ORG_ID, ENTERPRISE_RBAC_ENV};

/// Given no Stage 2 env, when GET /v1/stage2/flags is called, then every module is off and MOCK.
#[test]
fn given_no_stage_2_env_when_get_v1_stage2_flags_is_called_then_every_module_is_off_and_mock() {
    let daemon = start(&[], "off");
    let (status, headers, body) = http(daemon.port, "GET", "/v1/stage2/flags", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    let catalog: serde_json::Value = serde_json::from_str(&body).expect("catalog");
    assert_eq!(catalog["stage"], STAGE);
    assert_eq!(catalog["stub"], true);
    assert_eq!(catalog["label"], MOCK_LABEL);
    assert_eq!(catalog["note"], STUB_NOTE);
    let modules = catalog["modules"].as_array().expect("modules");
    assert_eq!(modules.len(), 10);
    assert!(modules.iter().all(|flag| {
        flag["enabled"] == false && flag["stub"] == true && flag["label"] == MOCK_LABEL
    }));

    let (post, _, post_body) = http(daemon.port, "POST", "/v1/stage2/flags", Some("{}"));
    assert_eq!(post, 405, "{post_body}");
    assert_board_has_no_cards(daemon.port);
}

/// Given JARVIS_STAGE2_VOICE=1, when the voice flag is read, then it stays a stub and other modules stay off.
#[test]
fn given_jarvis_stage2_voice_is_1_when_the_voice_flag_is_read_then_it_stays_a_stub_and_other_modules_stay_off(
) {
    let daemon = start(&[("JARVIS_STAGE2_VOICE", "1")], "voice-on");
    let catalog = catalog(daemon.port);
    let modules = catalog["modules"].as_array().expect("modules");
    let voice = modules
        .iter()
        .find(|flag| flag["id"] == "voice")
        .expect("voice");
    assert_eq!(voice["enabled"], true);
    assert_eq!(voice["stub"], true);
    assert_eq!(voice["label"], MOCK_LABEL);
    assert!(modules
        .iter()
        .filter(|flag| flag["id"] != "voice")
        .all(|flag| flag["enabled"] == false));

    let (status, _, body) = http(daemon.port, "GET", "/v1/stage2/flags/voice", None);
    assert_eq!(status, 200, "{body}");
    let voice_body: serde_json::Value = serde_json::from_str(&body).expect("voice");
    assert_eq!(voice_body["enabled"], true);
    assert_eq!(voice_body["stub"], true);
    assert_eq!(voice_body["label"], MOCK_LABEL);
    assert_eq!(voice_body["note"], STUB_NOTE);
    assert!(voice_body.get("error").is_none());

    let (plugins, _, plugins_body) = http(daemon.port, "GET", "/v1/stage2/flags/plugins", None);
    assert_eq!(plugins, 404, "{plugins_body}");
    let plugins_json: serde_json::Value = serde_json::from_str(&plugins_body).expect("plugins");
    assert_eq!(plugins_json["error"], OFF_ERROR);
    assert_eq!(plugins_json["enabled"], false);
    assert_eq!(plugins_json["stub"], true);
    assert_eq!(plugins_json["label"], MOCK_LABEL);
}

/// Given a value other than 1, when the module is requested, then the result is not found.
#[test]
fn given_a_value_other_than_1_when_the_module_is_requested_then_the_result_is_not_found() {
    let daemon = start(&[("JARVIS_STAGE2_VOICE", "true")], "voice-true");
    let (status, _, body) = http(daemon.port, "GET", "/v1/stage2/flags/voice", None);
    assert_eq!(status, 404, "{body}");
    let voice: serde_json::Value = serde_json::from_str(&body).expect("voice");
    assert_eq!(voice["error"], OFF_ERROR);
    assert_eq!(voice["enabled"], false);
    assert_eq!(voice["stub"], true);
    assert_eq!(voice["label"], MOCK_LABEL);
}

/// Given an unknown module, when it is requested, then the result is not found.
#[test]
fn given_an_unknown_module_when_it_is_requested_then_the_result_is_not_found() {
    let daemon = start(&[], "unknown");
    let (status, _, body) = http(daemon.port, "GET", "/v1/stage2/flags/not-a-module", None);
    assert_eq!(status, 404, "{body}");
    let unknown: serde_json::Value = serde_json::from_str(&body).expect("unknown");
    assert_eq!(unknown["error"], UNKNOWN_ERROR);
    assert_eq!(unknown["id"], "not-a-module");
    assert_eq!(unknown["stub"], true);
    assert_eq!(unknown["label"], MOCK_LABEL);
}

/// Given JARVIS_STAGE2_ENTERPRISE=1, when enterprise RBAC is unset, then the release stays single-org.
#[test]
fn given_jarvis_stage2_enterprise_is_1_when_enterprise_rbac_is_unset_then_the_release_stays_single_org(
) {
    let daemon = start(&[("JARVIS_STAGE2_ENTERPRISE", "1")], "enterprise");
    let (status, _, body) = http(daemon.port, "GET", "/v1/enterprise", None);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        format!(
            r#"{{"multi_org_rbac":false,"mode":"single-org","default_org_id":"{DEFAULT_ORG_ID}","migration":1}}"#
        )
    );

    let (flag_status, _, flag_body) = http(daemon.port, "GET", "/v1/stage2/flags/enterprise", None);
    assert_eq!(flag_status, 200, "{flag_body}");
    let flag: serde_json::Value = serde_json::from_str(&flag_body).expect("enterprise flag");
    assert_eq!(flag["enabled"], true);
    assert_eq!(flag["stub"], true);
    assert_eq!(flag["label"], MOCK_LABEL);
    assert_eq!(flag["env"], "JARVIS_STAGE2_ENTERPRISE");
    assert_board_has_no_cards(daemon.port);
}

struct Running {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

fn start(env: &[(&str, &str)], label: &str) -> Running {
    let data = temp_dir(label);
    let port = ephemeral_port();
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
    for name in module_env_names() {
        command.env_remove(name);
    }
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn jarvisd");
    let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
    let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
    let mut running = Running {
        port,
        child: Some(child),
        stdout: Some(stdout),
        stderr: Some(stderr),
    };
    running.wait_until_accepting();
    running
}

impl Running {
    fn wait_until_accepting(&mut self) {
        let start = Instant::now();
        let port = self.port;
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd exited before accepting on 127.0.0.1:{port}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return;
            }
            if start.elapsed() > Duration::from_secs(5) {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd did not listen on 127.0.0.1:{port}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                let _ = child.wait();
            }
        }
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().expect("stdout thread"))
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().expect("stderr thread"))
            .unwrap_or_default();
        (stdout, stderr)
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }

    fn kill_and_reap(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Running {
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

fn catalog(port: u16) -> serde_json::Value {
    let (status, _, body) = http(port, "GET", "/v1/stage2/flags", None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).expect("catalog")
}

fn assert_board_has_no_cards(port: u16) {
    let (status, _, body) = http(port, "GET", "/v1/projects/jarvis/board", None);
    assert_eq!(status, 200, "{body}");
    let board: serde_json::Value = serde_json::from_str(&body).expect("board");
    let cards: usize = board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .map(|lane| lane["cards"].as_array().expect("cards").len())
        .sum();
    assert_eq!(cards, 0, "reading flags must not create cards: {body}");
    assert!(
        board["rejected"].as_array().expect("rejected").is_empty(),
        "reading flags must not record a rejection: {body}"
    );
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvisd-stage2-flags-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("temp dir");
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
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(request.as_bytes()).expect("write");
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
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
