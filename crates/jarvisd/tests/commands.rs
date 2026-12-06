//! The command catalog is served by the daemon and does not append events.
//!
//! `GET /v1/commands` returns the palette catalog. `POST /v1/commands/resolve`
//! maps a spoken phrase to a command id. The event log stays empty.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_commands::{catalog, Availability};
use jarvis_store::EventStore;

/// GET /v1/commands returns the palette catalog, and POST /v1/commands/resolve maps a spoken phrase, without appending an event.
#[test]
fn get_v1_commands_returns_the_catalog_and_resolve_maps_a_phrase_without_appending_events() {
    let data = temp_dir();
    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&[
        "--port",
        &port.to_string(),
        "--data-dir",
        &data.display().to_string(),
    ]);
    daemon.wait_until_accepting(port);

    let (status, headers, body) = http(port, "GET", "/v1/commands", None);
    assert_eq!(status, 200, "{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "{headers}"
    );
    let served: jarvis_commands::Catalog = serde_json::from_str(&body).expect("catalog json");
    assert_eq!(served, catalog().clone());

    let (status, _, body) = http(
        port,
        "POST",
        "/v1/commands/resolve",
        Some(r#"{"phrase":"  show the board  "}"#),
    );
    assert_eq!(status, 200, "{body}");
    let resolved: serde_json::Value = serde_json::from_str(&body).expect("resolve json");
    assert_eq!(resolved["command_id"].as_str(), Some("mode.board"));
    assert_eq!(resolved["one_way_door"].as_bool(), Some(false));
    assert_eq!(resolved["availability"].as_str(), Some("live"));
    assert_eq!(resolved["effect"].as_str(), Some("navigate"));

    let (status, _, body) = http(
        port,
        "POST",
        "/v1/commands/resolve",
        Some(r#"{"phrase":"deploy"}"#),
    );
    assert_eq!(status, 200, "{body}");
    let deploy: serde_json::Value = serde_json::from_str(&body).expect("deploy json");
    assert_eq!(deploy["command_id"].as_str(), Some("deploy.start"));
    assert_eq!(deploy["one_way_door"].as_bool(), Some(true));
    assert_eq!(deploy["availability"].as_str(), Some("mock"));
    let catalog_deploy = catalog()
        .commands
        .iter()
        .find(|command| command.id == "deploy.start")
        .expect("deploy");
    assert_eq!(catalog_deploy.availability, Availability::Mock);

    let (status, _, body) = http(
        port,
        "POST",
        "/v1/commands/resolve",
        Some(r#"{"phrase":"make me a sandwich"}"#),
    );
    assert_eq!(status, 404, "{body}");
    assert!(body.contains("unknown command"), "{body}");

    drop(daemon);
    let db = data.join("events.sqlite");
    assert!(db.is_file(), "daemon did not open the event log");
    let ids = EventStore::open(&db)
        .expect("open log")
        .card_ids()
        .expect("card ids");
    assert!(ids.is_empty(), "command routes appended events: {ids:?}");
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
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

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path =
        std::env::temp_dir().join(format!("jarvisd-commands-{}-{nanos}", std::process::id()));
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
    let content_type = if body.is_some() {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n{content_type}Content-Length: {}\r\n\r\n{payload}",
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
