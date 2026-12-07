//! P0-1 Welcome & Auto-Detect: `GET /v1/onboarding/detect`, `GET /v1/onboarding/status`
//! and `POST /v1/onboarding/complete` against a real `jarvisd` process.
//!
//! The daemon gets a temp data dir, a temp workspace root holding two real git
//! repositories, and `JARVIS_OLLAMA_ADDR` pointing at a local fake Ollama that serves
//! `/api/tags`, so every detection branch is exercised for real.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

struct Daemon {
    child: Child,
}

impl Daemon {
    fn spawn(port: u16, data: &Path, workspace: &Path, ollama: &str) -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_WORKSPACE_ROOT", workspace)
            .env("JARVIS_OLLAMA_ADDR", ollama)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(
                fs::File::create(data.join(format!("jarvisd-{port}.stderr")))
                    .map(Stdio::from)
                    .unwrap_or_else(|_| Stdio::null()),
            )
            .spawn()
            .expect("spawn jarvisd");
        let started = Instant::now();
        loop {
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "jarvisd did not listen on {port}"
            );
            thread::sleep(Duration::from_millis(25));
        }
        Self { child }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvisd-onboarding-{tag}-{}-{nanos}",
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

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut attempts = 0;
    let mut stream = loop {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
            Ok(stream) => break stream,
            Err(err) if attempts < 20 => {
                attempts += 1;
                eprintln!("connect retry {attempts}: {err}");
                thread::sleep(Duration::from_millis(100));
            }
            Err(err) => panic!("connect 127.0.0.1:{port}: {err}"),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("read timeout");
    let payload = body.unwrap_or("");
    let content_type = if body.is_some() {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{content_type}Content-Length: {}\r\n\r\n{payload}",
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
            Err(err) => panic!("read: {err}"),
        }
    }
    let text = String::from_utf8(raw).expect("utf8");
    let (head, rest) = text.split_once("\r\n\r\n").expect("headers");
    let code: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .expect("status code");
    let json = serde_json::from_str(rest.trim()).unwrap_or(Value::Null);
    (code, json)
}

fn git_init(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let ok = Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .current_dir(dir)
        .status()
        .expect("git init")
        .success();
    assert!(ok, "git init {}", dir.display());
}

fn fake_ollama() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = r#"{"models":[{"name":"llama3.3:latest"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    addr.to_string()
}

/// P0-1: detect returns real llms (Ollama reachability + models), CLIs from PATH,
/// git repos under JARVIS_WORKSPACE_ROOT, VM tiers, and completed=false on a fresh dir.
#[test]
fn detect_reports_real_llms_clis_repos_and_vm_tiers_on_a_fresh_data_dir() {
    let data = temp_dir("data");
    let workspace = temp_dir("ws");
    git_init(&workspace.join("alpha"));
    git_init(&workspace.join("beta"));
    fs::create_dir_all(workspace.join("not-a-repo")).unwrap();
    let ollama = fake_ollama();
    let port = ephemeral_port();
    let _daemon = Daemon::spawn(port, &data, &workspace, &ollama);

    let (code, body) = http(port, "GET", "/v1/onboarding/detect", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["completed"], Value::Bool(false));
    assert_eq!(body["providers_configured"], 0);

    let llms = body["llms"].as_array().expect("llms array");
    let local = llms
        .iter()
        .find(|l| l["kind"] == "ollama")
        .expect("ollama entry");
    assert_eq!(local["address"].as_str(), Some(ollama.as_str()));
    assert_eq!(local["available"], Value::Bool(true), "{local}");
    assert_eq!(local["models"][0].as_str(), Some("llama3.3:latest"));
    assert_eq!(local["configured"], Value::Bool(false));

    let clis = body["clis"].as_array().expect("clis array");
    let names: Vec<&str> = clis.iter().filter_map(|c| c["name"].as_str()).collect();
    assert_eq!(
        names,
        ["claude", "codex", "gemini", "ollama", "git", "gh", "rg", "bwrap", "podman", "docker"]
    );
    let git = clis.iter().find(|c| c["name"] == "git").unwrap();
    assert_eq!(
        git["found"],
        Value::Bool(true),
        "git is on PATH in CI: {git}"
    );
    assert!(git["path"].as_str().unwrap_or("").ends_with("git"));

    let repos = body["repos"].as_array().expect("repos array");
    let repo_names: Vec<&str> = repos.iter().filter_map(|r| r["name"].as_str()).collect();
    assert_eq!(repo_names, ["alpha", "beta"], "{repos:?}");
    assert_eq!(repos[0]["branch"].as_str(), Some("main"));

    let tiers = body["vm_tiers"].as_array().expect("vm_tiers array");
    assert!(!tiers.is_empty());
    for tier in tiers {
        assert!(
            tier["id"].is_string() && tier["available"].is_boolean(),
            "{tier}"
        );
    }

    let _ = fs::remove_dir_all(&data);
    let _ = fs::remove_dir_all(&workspace);
}

/// P0-1: completing (or skipping) the wizard persists a marker in the data dir that
/// survives a daemon restart, and providers configured are counted by status.
#[test]
fn complete_persists_the_marker_across_restart_and_status_counts_providers() {
    let data = temp_dir("data2");
    let workspace = temp_dir("ws2");
    let ollama = "127.0.0.1:9".to_string();

    {
        let port = ephemeral_port();
        let _daemon = Daemon::spawn(port, &data, &workspace, &ollama);
        let (code, status) = http(port, "GET", "/v1/onboarding/status", None);
        assert_eq!(code, 200);
        assert_eq!(status["completed"], Value::Bool(false));
        assert_eq!(status["providers_configured"], 0);

        let (code, saved) = http(
            port,
            "POST",
            "/v1/onboarding/complete",
            Some(r#"{"skipped":true,"project":"jarvis"}"#),
        );
        assert_eq!(code, 200, "{saved}");
        assert_eq!(saved["completed"], Value::Bool(true));
        assert_eq!(saved["skipped"], Value::Bool(true));
        assert!(data.join("onboarding.json").is_file());

        let (code, _) = http(
            port,
            "POST",
            "/v1/llm/providers",
            Some(
                r#"{"id":"local-ollama","name":"Local","protocol":"ollama","base_url":"http://127.0.0.1:11434","default_model":"llama3.3","auth_mode":"none"}"#,
            ),
        );
        assert_eq!(code, 200);
    }

    let port = ephemeral_port();
    let _daemon = Daemon::spawn(port, &data, &workspace, &ollama);
    let (code, status) = http(port, "GET", "/v1/onboarding/status", None);
    assert_eq!(code, 200);
    assert_eq!(status["completed"], Value::Bool(true), "{status}");
    assert_eq!(status["skipped"], Value::Bool(true));
    assert_eq!(status["providers_configured"], 1);

    let (code, detect) = http(port, "GET", "/v1/onboarding/detect", None);
    assert_eq!(code, 200);
    assert_eq!(detect["completed"], Value::Bool(true));
    let local = detect["llms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["kind"] == "ollama")
        .unwrap()
        .clone();
    assert_eq!(local["available"], Value::Bool(false), "port 9 is closed");
    assert_eq!(local["configured"], Value::Bool(true));
    assert!(detect["llms"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["kind"] == "provider" && l["id"] == "local-ollama"));

    let _ = fs::remove_dir_all(&data);
    let _ = fs::remove_dir_all(&workspace);
}
