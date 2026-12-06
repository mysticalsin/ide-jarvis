//! Project settings read and write `projects/<id>/config.json` in the daemon data directory.
//!
//! A missing file is empty. The route does not invent a name, a remote, or a gateway.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

struct Daemon {
    child: std::process::Child,
    port: u16,
    data_dir: PathBuf,
}

impl Daemon {
    fn spawn(data_dir: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(&data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self {
            child,
            port,
            data_dir,
        };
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
            serde_json::from_str(&text).unwrap_or(Value::String(text))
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

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("jarvis-settings-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn config_file(data_dir: &Path, project_id: &str) -> PathBuf {
    data_dir
        .join("projects")
        .join(project_id)
        .join("config.json")
}

fn saved_body() -> Value {
    json!({
        "name": "IDE Jarvis",
        "remotes": [
            {"name": "origin", "url": "git@github.com:example/ide-jarvis.git"},
            {"name": "upstream", "url": "https://example.com/ide-jarvis.git"}
        ],
        "default_model_gateway": "https://gateway.example/v1"
    })
}

/// The settings page reads name, remotes, and the default model gateway from jarvisd config when the file exists.
#[test]
fn reads_name_remotes_and_default_model_gateway_from_an_existing_config_file() {
    let data_dir = temp_dir("read");
    let raw = concat!(
        "{\n",
        "  \"name\": \"Acme\",\n",
        "  \"remotes\": [{ \"name\": \"origin\", \"url\": \"git@example.com:acme.git\" }],\n",
        "  \"default_model_gateway\": \"gateway.example:443\"\n",
        "}\n"
    );
    let path = config_file(&data_dir, "acme");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, raw).unwrap();

    let daemon = Daemon::spawn(data_dir);
    let (code, body) = daemon.http("GET", "/v1/projects/acme/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["exists"], true);
    assert_eq!(body["source"], "file");
    assert_eq!(body["config_path"], "projects/acme/config.json");
    assert_eq!(body["name"], "Acme");
    assert_eq!(body["remotes"][0]["name"], "origin");
    assert_eq!(body["remotes"][0]["url"], "git@example.com:acme.git");
    assert_eq!(body["default_model_gateway"], "gateway.example:443");
    assert_eq!(body["remotes"].as_array().unwrap().len(), 1);
}

/// A project with no config file does not receive an invented name, remote, or gateway.
#[test]
fn missing_config_returns_empty_fields_and_does_not_invent_values() {
    let data_dir = temp_dir("missing");
    let daemon = Daemon::spawn(data_dir.clone());
    let (code, body) = daemon.http("GET", "/v1/projects/jarvis/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["exists"], false);
    assert_eq!(body["source"], "missing");
    assert_eq!(body["name"], "");
    assert_eq!(body["remotes"], json!([]));
    assert_eq!(body["default_model_gateway"], "");
    assert!(
        !config_file(&daemon.data_dir, "jarvis").exists(),
        "GET created a config file"
    );
}

/// Saving writes name, remotes, and the default model gateway into the jarvisd config file.
#[test]
fn writes_name_remotes_and_default_model_gateway_into_the_config_file() {
    let data_dir = temp_dir("write");
    let daemon = Daemon::spawn(data_dir);
    let payload = saved_body().to_string();
    let (code, body) = daemon.http("POST", "/v1/projects/jarvis/settings", Some(&payload));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["source"], "file");
    assert_eq!(body["name"], "IDE Jarvis");
    assert_eq!(body["default_model_gateway"], "https://gateway.example/v1");
    assert_eq!(body["remotes"][1]["name"], "upstream");

    let stored: Value =
        serde_json::from_str(&fs::read_to_string(config_file(&daemon.data_dir, "jarvis")).unwrap())
            .unwrap();
    assert_eq!(stored["name"], "IDE Jarvis");
    assert_eq!(
        stored["remotes"][0]["url"],
        "git@github.com:example/ide-jarvis.git"
    );
    assert_eq!(
        stored["default_model_gateway"],
        "https://gateway.example/v1"
    );
    assert!(
        stored.get("exists").is_none(),
        "the file is config, not the HTTP wrapper"
    );

    let cleared = json!({
        "name": "IDE Jarvis",
        "remotes": [],
        "default_model_gateway": ""
    })
    .to_string();
    let (code, body) = daemon.http("POST", "/v1/projects/jarvis/settings", Some(&cleared));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["remotes"], json!([]));
    assert_eq!(body["default_model_gateway"], "");
    let (code, body) = daemon.http("GET", "/v1/projects/jarvis/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["default_model_gateway"], "");
    assert_eq!(body["name"], "IDE Jarvis");
}

/// A new daemon process reads the config file written by the previous process.
#[test]
fn a_restart_reads_the_same_config_file() {
    let data_dir = temp_dir("restart");
    let payload = saved_body().to_string();
    {
        let daemon = Daemon::spawn(data_dir.clone());
        let (code, body) = daemon.http("POST", "/v1/projects/jarvis/settings", Some(&payload));
        assert_eq!(code, 200, "{body}");
    }
    let daemon = Daemon::spawn(data_dir);
    let (code, body) = daemon.http("GET", "/v1/projects/jarvis/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["source"], "file");
    assert_eq!(body["name"], "IDE Jarvis");
    assert_eq!(body["remotes"][0]["name"], "origin");
    assert_eq!(body["default_model_gateway"], "https://gateway.example/v1");
}

/// Rejected settings leave the config file unchanged.
#[test]
fn invalid_settings_do_not_replace_the_config_file() {
    let data_dir = temp_dir("invalid");
    let path = config_file(&data_dir, "jarvis");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = saved_body().to_string();
    fs::write(&path, format!("{original}\n")).unwrap();
    let before = fs::read(&path).unwrap();
    let daemon = Daemon::spawn(data_dir);

    for payload in [
        json!({"name": "  ", "remotes": [], "default_model_gateway": ""}),
        json!({"name": "IDE Jarvis", "remotes": [], "default_model_gateway": "not a gateway"}),
        json!({
            "name": "IDE Jarvis",
            "remotes": [
                {"name": "origin", "url": "git@example.com:a.git"},
                {"name": "origin", "url": "git@example.com:b.git"}
            ],
            "default_model_gateway": ""
        }),
        json!({"name": "IDE Jarvis", "remotes": [{"name": "origin", "url": "nospace"}], "default_model_gateway": ""}),
    ] {
        let (code, body) = daemon.http(
            "POST",
            "/v1/projects/jarvis/settings",
            Some(&payload.to_string()),
        );
        assert_eq!(code, 400, "{payload} -> {body}");
        assert_eq!(body["error"], "invalid_settings");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

/// A project id cannot leave the daemon data directory.
#[test]
fn a_project_id_cannot_escape_the_data_directory() {
    let data_dir = temp_dir("escape");
    let daemon = Daemon::spawn(data_dir.clone());
    let (code, body) = daemon.http("GET", "/v1/projects/%2e%2e/settings", None);
    assert_eq!(code, 400, "{body}");
    assert_eq!(body["error"], "invalid_project_id");
    assert!(!data_dir.join("config.json").exists());
    let payload = saved_body().to_string();
    let (code, body) = daemon.http("POST", "/v1/projects/%2e%2e/settings", Some(&payload));
    assert_eq!(code, 400, "{body}");
    assert!(!data_dir.join("config.json").exists());
    assert!(
        !data_dir.join("projects").exists(),
        "a rejected project id created a project directory"
    );
}

/// A config file that is not the settings schema is not served as project settings.
#[test]
fn an_unreadable_config_file_is_not_returned_as_settings() {
    let data_dir = temp_dir("corrupt");
    let path = config_file(&data_dir, "jarvis");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{").unwrap();
    let daemon = Daemon::spawn(data_dir);
    let (code, body) = daemon.http("GET", "/v1/projects/jarvis/settings", None);
    assert_eq!(code, 409, "{body}");
    assert_eq!(body["error"], "invalid_config");
    assert!(body.get("name").is_none());

    let payload = saved_body().to_string();
    let (code, body) = daemon.http("POST", "/v1/projects/jarvis/settings", Some(&payload));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["name"], "IDE Jarvis");
    let (code, body) = daemon.http("GET", "/v1/projects/jarvis/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["source"], "file");
    assert_eq!(body["default_model_gateway"], "https://gateway.example/v1");
}

/// Two project ids keep separate config files.
#[test]
fn project_settings_are_stored_per_project_id() {
    let data_dir = temp_dir("split");
    let daemon = Daemon::spawn(data_dir);
    let first = json!({
        "name": "One",
        "remotes": [{"name": "origin", "url": "git@example.com:one.git"}],
        "default_model_gateway": "127.0.0.1:8080"
    });
    let second = json!({
        "name": "Two",
        "remotes": [],
        "default_model_gateway": "https://other.example"
    });
    let (code, body) = daemon.http(
        "POST",
        "/v1/projects/one/settings",
        Some(&first.to_string()),
    );
    assert_eq!(code, 200, "{body}");
    let (code, body) = daemon.http(
        "POST",
        "/v1/projects/two/settings",
        Some(&second.to_string()),
    );
    assert_eq!(code, 200, "{body}");
    let (code, body) = daemon.http("GET", "/v1/projects/one/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["name"], "One");
    assert_eq!(body["default_model_gateway"], "127.0.0.1:8080");
    let (code, body) = daemon.http("GET", "/v1/projects/two/settings", None);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["name"], "Two");
    assert_eq!(body["remotes"], json!([]));
}
