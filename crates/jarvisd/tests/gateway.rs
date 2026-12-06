//! Daemon surface for the M13 gateway scaffold.
//!
//! The running process labels the provider and keychain `MOCK`, reports the OS
//! keychain as not linked, and does not send a call when no secret is loaded.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;

#[test]
fn get_v1_gateway_labels_mock_and_omits_the_retired_voice_model() {
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(port);
    daemon.wait_until_accepting();
    let (status, body) = http(port, "GET", "/v1/gateway", None);
    assert_eq!(status, 200, "{body}");
    let json: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(json["provider"], "MOCK");
    assert_eq!(json["keychain"], "MOCK");
    assert_eq!(json["os_keychain"], "not_linked");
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
    assert_eq!(denied["keychain"], "MOCK");
    assert_eq!(denied["slot"], "byo:default");
    assert!(!denied.to_string().contains(prompt_key));
    assert!(!denied.to_string().contains("Northwind"));

    let (status, log) = http(port, "GET", "/v1/gateway/log", None);
    assert_eq!(status, 200, "{log}");
    let log: Value = serde_json::from_str(&log).expect("log json");
    assert_eq!(log["provider"], "MOCK");
    assert_eq!(log["entries"].as_array().map(Vec::len), Some(0));
}

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(port: u16) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string()])
            .env_remove("JARVIS_GATEWAY_CONFIG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        let stdout = pipe(child.stdout.take().expect("stdout"));
        let stderr = pipe(child.stderr.take().expect("stderr"));
        Self {
            port,
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn wait_until_accepting(&mut self) {
        let start = Instant::now();
        let port = self.port;
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!("jarvisd exited\nstdout:\n{stdout}\nstderr:\n{stderr}");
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
                let (stdout, stderr) = self.output();
                panic!("jarvisd did not listen\nstdout:\n{stdout}\nstderr:\n{stderr}");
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
