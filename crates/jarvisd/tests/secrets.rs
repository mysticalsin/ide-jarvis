//! Daemon surface for the secrets vault flag.
//!
//! The binary is the real `jarvisd`. With the flag unset, `GET /v1/secrets`
//! reports the vault disabled and no vault file is created. With
//! `JARVIS_SECRETS_VAULT=1`, the body is labeled MOCK and still has no secret value.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_secrets::{
    flags_from_value, inspect_mock_file, SecretScope, Vault, VaultStatus, MOCK_LABEL,
    SECRETS_VAULT_ENV, VAULT_FILE,
};

const FIXTURE: &str = "mock-value-not-a-credential";

/// Given the daemon starts without JARVIS_SECRETS_VAULT, when GET /v1/secrets is called, then the vault is disabled and no file is written.
#[test]
fn given_the_daemon_starts_without_jarvis_secrets_vault_when_get_v1_secrets_is_called_then_the_vault_is_disabled(
) {
    let data = temp_dir("off");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        None,
    );
    daemon.wait_until_accepting(port);

    let (health, _, health_body) = http(port, "GET", "/v1/health", None);
    assert_eq!(health, 200, "{health_body}");

    let (status, headers, body) = http(port, "GET", "/v1/secrets", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    assert_eq!(body, VaultStatus::disabled().json());
    assert!(!body.contains(MOCK_LABEL));
    assert!(!body.contains(FIXTURE));
    assert!(!data.join(VAULT_FILE).exists());
    drop(daemon);
}

/// Given JARVIS_SECRETS_VAULT=1, when GET /v1/secrets is called, then the body is labeled MOCK and omits stored values.
#[test]
fn given_jarvis_secrets_vault_is_1_when_get_v1_secrets_is_called_then_the_body_is_labeled_mock_and_omits_values(
) {
    let data = temp_dir("on");
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(
        &[
            "--port",
            &port.to_string(),
            "--data-dir",
            &data.display().to_string(),
        ],
        Some("1"),
    );
    daemon.wait_until_accepting(port);

    let path = data.join(VAULT_FILE);
    let info = inspect_mock_file(&path).expect("mock file");
    assert_eq!(info.label, MOCK_LABEL);
    assert!(!info.keychain_linked);
    assert!(!info.tables.iter().any(|name| name == "events"));

    let vault = Vault::open(&path, flags_from_value(Some("1"))).expect("reopen");
    vault
        .put(&SecretScope::new("local", "card-1"), "API_TOKEN", FIXTURE)
        .expect("put");

    let (status, _, body) = http(port, "GET", "/v1/secrets", None);
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, VaultStatus::mock().json());
    assert!(body.contains(MOCK_LABEL));
    assert!(!body.contains(FIXTURE));
    assert!(!body.contains("API_TOKEN"));
    drop(daemon);
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(args: &[&str], vault_flag: Option<&str>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_jarvisd"));
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_remove(SECRETS_VAULT_ENV);
        if let Some(value) = vault_flag {
            command.env(SECRETS_VAULT_ENV, value);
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

    fn wait_until_accepting(&mut self, port: u16) {
        let start = Instant::now();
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
        "jarvisd-secrets-{label}-{}-{nanos}",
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
