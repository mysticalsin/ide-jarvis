//! Local screenshot attach. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. The image bytes are a real PNG.
//! A restart is a new process on the same data directory.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0xFC, 0xCF, 0xC0, 0x50,
    0x0F, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xA9, 0x8C, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

const SHA: &str = "c414cd0e204de974f73753c7e28d7638e7b3691bb8b1a2bab6b25bb7fed7ce77";

struct Upload<'a> {
    card: &'a str,
    org: &'a str,
    content_type: &'a str,
    filename: &'a str,
    source: &'a str,
    body: &'a [u8],
}

/// Given a local PNG, When it is attached to an existing card, Then the board lists it with source local, the bytes read back, and the lane stays.
#[test]
fn given_a_local_png_when_attached_to_a_card_then_the_board_lists_it_the_bytes_read_back_and_the_lane_stays(
) {
    let dir = temp_dir("local");
    let mut daemon = Daemon::spawn(&dir);
    daemon.ready();
    import(&daemon, "shots", &idea("e1", 1, "local", "Local shot"));
    let (status, body) = daemon.attach(Upload {
        card: "local",
        org: "amaris",
        content_type: "image/png",
        filename: "dot.png",
        source: "local",
        body: PNG,
    });
    assert_eq!(status, 201, "{body}");
    let created: Value = serde_json::from_str(&body).expect("created json");
    assert_eq!(created["source"], "local");
    assert_eq!(created["lane"], "ideas");
    assert_eq!(created["bytes"], PNG.len());
    assert_eq!(created["sha256"], SHA);
    assert_eq!(created["media_type"], "image/png");
    assert_eq!(created["name"], "dot.png");
    let artifact = created["artifact_id"].as_str().expect("artifact id");
    assert!(artifact.starts_with(SHA), "{artifact}");

    let board = daemon.board("shots");
    let card = card_in(&board, "ideas", "local");
    assert_eq!(card["screenshots"].as_array().expect("shots").len(), 1);
    assert_eq!(card["screenshots"][0]["source"], "local");
    assert_eq!(card["screenshots"][0]["artifact_id"], artifact);
    assert!(card_in_lane(&board, "working", "local").is_none());

    let (status, bytes) = daemon.bytes("local", "shots", "amaris", artifact);
    assert_eq!(status, 200, "bytes status {status}");
    assert_eq!(bytes, PNG);

    let (status, body) = daemon.attach(Upload {
        card: "local",
        org: "other",
        content_type: "image/png",
        filename: "dot.png",
        source: "local",
        body: PNG,
    });
    assert_eq!(status, 404, "wrong org must not attach: {body}");
    let board = daemon.board("shots");
    assert_eq!(
        card_in(&board, "ideas", "local")["screenshots"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let events = daemon.inspector("local", "shots");
    let shot = events
        .iter()
        .find(|event| event["kind"]["type"] == "screenshot_attached")
        .expect("event");
    assert!(
        shot["kind"].get("data").is_none(),
        "bytes stay out of the event"
    );
    assert_eq!(shot["kind"]["bytes"], PNG.len());
}

/// Given a file that is not an image, When attach is called, Then it is refused and no event is stored.
#[test]
fn given_a_file_that_is_not_an_image_when_attach_is_called_then_it_is_refused_and_no_event_is_stored(
) {
    let dir = temp_dir("text");
    let mut daemon = Daemon::spawn(&dir);
    daemon.ready();
    import(&daemon, "shots", &idea("e1", 1, "plain", "Plain"));

    let (status, body) = daemon.attach(Upload {
        card: "plain",
        org: "amaris",
        content_type: "text/plain",
        filename: "note.txt",
        source: "local",
        body: b"hello",
    });
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("content-type"), "{body}");

    let (status, body) = daemon.attach(Upload {
        card: "plain",
        org: "amaris",
        content_type: "image/png",
        filename: "note.png",
        source: "local",
        body: b"not an image",
    });
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("not an image"), "{body}");

    let (status, body) = daemon.attach(Upload {
        card: "plain",
        org: "amaris",
        content_type: "image/jpeg",
        filename: "note.jpg",
        source: "local",
        body: PNG,
    });
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("does not match"), "{body}");

    let (status, body) = daemon.attach(Upload {
        card: "plain",
        org: "amaris",
        content_type: "image/png",
        filename: "note.png",
        source: "camera",
        body: PNG,
    });
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("source"), "{body}");

    let mut huge = vec![0_u8; 8 * 1024 * 1024 + 1];
    huge[..PNG.len()].copy_from_slice(PNG);
    let (status, _) = daemon.attach(Upload {
        card: "plain",
        org: "amaris",
        content_type: "image/png",
        filename: "big.png",
        source: "local",
        body: &huge,
    });
    assert!(
        status == 413 || status == 400,
        "oversized image must be refused, got {status}"
    );

    let events = daemon.inspector("plain", "shots");
    assert!(
        events
            .iter()
            .all(|event| event["kind"]["type"] != "screenshot_attached"),
        "refused attach stored an event: {events:?}"
    );
    assert!(
        !dir.join("screenshots").exists(),
        "refused attach wrote a file"
    );
    let board = daemon.board("shots");
    assert!(
        card_in(&board, "ideas", "plain")
            .get("screenshots")
            .is_none()
            || card_in(&board, "ideas", "plain")["screenshots"]
                .as_array()
                .unwrap()
                .is_empty()
    );
}

/// Given a dropped card, When attach is called, Then the board rejects it and the file is not stored.
#[test]
fn given_a_dropped_card_when_attach_is_called_then_the_board_rejects_it_and_the_file_is_not_stored()
{
    let dir = temp_dir("dropped");
    let mut daemon = Daemon::spawn(&dir);
    daemon.ready();
    let log = format!(
        "{}\n{}\n",
        idea("e1", 1, "gone", "Gone"),
        event("e2", 2, "gone", r#"{"type":"dropped","reason":"no"}"#)
    );
    import(&daemon, "shots", &log);
    let (status, body) = daemon.attach(Upload {
        card: "gone",
        org: "amaris",
        content_type: "image/png",
        filename: "dot.png",
        source: "local",
        body: PNG,
    });
    assert_eq!(status, 409, "{body}");
    let rejected: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(rejected["rejection"], "IllegalTransition");
    let board = daemon.board("shots");
    assert!(
        card_in(&board, "dropped", "gone")
            .get("screenshots")
            .is_none()
            || card_in(&board, "dropped", "gone")["screenshots"]
                .as_array()
                .unwrap()
                .is_empty()
    );
    assert!(
        !dir.join("screenshots").exists(),
        "rejected attach wrote a file"
    );
    let events = daemon.inspector("gone", "shots");
    assert_eq!(events.len(), 2, "{events:?}");
}

/// Given the daemon restarts, When the board is read, Then the same screenshot is still listed and the bytes read back.
#[test]
fn given_the_daemon_restarts_when_the_board_is_read_then_the_same_screenshot_is_still_listed() {
    let dir = temp_dir("restart");
    let artifact = {
        let mut daemon = Daemon::spawn(&dir);
        daemon.ready();
        import(&daemon, "shots", &idea("e1", 1, "local", "Local shot"));
        let (status, body) = daemon.attach(Upload {
            card: "local",
            org: "amaris",
            content_type: "image/png",
            filename: "dot.png",
            source: "local",
            body: PNG,
        });
        assert_eq!(status, 201, "{body}");
        let created: Value = serde_json::from_str(&body).unwrap();
        let artifact = created["artifact_id"].as_str().unwrap().to_owned();
        daemon.sigkill();
        artifact
    };
    let mut daemon = Daemon::spawn(&dir);
    daemon.ready();
    let board = daemon.board("shots");
    let card = card_in(&board, "ideas", "local");
    assert_eq!(card["screenshots"][0]["artifact_id"], artifact);
    assert_eq!(card["screenshots"][0]["source"], "local");
    let (status, bytes) = daemon.bytes("local", "shots", "amaris", &artifact);
    assert_eq!(status, 200);
    assert_eq!(bytes, PNG);
}

/// Given source mock, When attached, Then the projection says mock and the lane stays.
#[test]
fn given_source_mock_when_attached_then_the_projection_says_mock_and_the_lane_stays() {
    let dir = temp_dir("mock");
    let mut daemon = Daemon::spawn(&dir);
    daemon.ready();
    import(&daemon, "shots", &idea("e1", 1, "standin", "Stand-in"));
    let (status, body) = daemon.attach(Upload {
        card: "standin",
        org: "amaris",
        content_type: "image/png",
        filename: "stand.png",
        source: "mock",
        body: PNG,
    });
    assert_eq!(status, 201, "{body}");
    let created: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(created["source"], "mock");
    assert_eq!(created["lane"], "ideas");
    let board = daemon.board("shots");
    assert_eq!(
        card_in(&board, "ideas", "standin")["screenshots"][0]["source"],
        "mock"
    );
}

fn idea(id: &str, seq: u64, card: &str, title: &str) -> String {
    event(
        id,
        seq,
        card,
        &format!(r#"{{"type":"idea_captured","title":"{title}"}}"#),
    ) + "\n"
}

fn event(id: &str, seq: u64, card: &str, kind: &str) -> String {
    format!(
        r#"{{"id":"{id}","seq":{seq},"ts_ms":{seq},"org_id":"amaris","project_id":"shots","card_id":"{card}","kind":{kind}}}"#
    )
}

fn import(daemon: &Daemon, project: &str, body: &str) {
    let (status, raw) = daemon.post(
        &format!("/v1/projects/{project}/import"),
        "application/x-ndjson",
        &[],
        body.as_bytes(),
    );
    assert_eq!(status, 200, "{raw}");
}

fn card_in<'a>(board: &'a Value, lane: &str, id: &str) -> &'a Value {
    card_in_lane(board, lane, id).unwrap_or_else(|| panic!("{id} not in {lane}: {board}"))
}

fn card_in_lane<'a>(board: &'a Value, lane: &str, id: &str) -> Option<&'a Value> {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|column| {
            if column["lane"] != lane {
                return None;
            }
            column["cards"]
                .as_array()
                .unwrap()
                .iter()
                .find(|card| card["id"] == id)
        })
}

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "jarvis-shot-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

struct Daemon {
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data_dir: &Path) -> Self {
        let port = free_port();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data_dir)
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

    fn ready(&mut self) {
        let start = Instant::now();
        loop {
            if self.child.as_mut().unwrap().try_wait().unwrap().is_some() {
                let (out, err) = self.output();
                panic!("jarvisd exited\n{out}\n{err}");
            }
            if TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
                Duration::from_millis(200),
            )
            .is_ok()
            {
                return;
            }
            if start.elapsed() > Duration::from_secs(8) {
                let (out, err) = self.output();
                panic!("jarvisd did not listen\n{out}\n{err}");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn attach(&self, shot: Upload<'_>) -> (u16, String) {
        let path = format!(
            "/v1/cards/{}/screenshots?project_id=shots&org_id={}",
            shot.card, shot.org
        );
        self.post(
            &path,
            shot.content_type,
            &[
                ("x-jarvis-filename", shot.filename),
                ("x-jarvis-source", shot.source),
            ],
            shot.body,
        )
    }

    fn bytes(&self, card: &str, project: &str, org: &str, artifact: &str) -> (u16, Vec<u8>) {
        let path =
            format!("/v1/cards/{card}/screenshots/{artifact}?project_id={project}&org_id={org}");
        let (status, _, bytes) = http(self.port, "GET", &path, None, &[], None);
        (status, bytes)
    }

    fn board(&self, project: &str) -> Value {
        let (status, _, bytes) = http(
            self.port,
            "GET",
            &format!("/v1/projects/{project}/board"),
            None,
            &[],
            None,
        );
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&bytes));
        serde_json::from_slice(&bytes).unwrap()
    }

    fn inspector(&self, card: &str, project: &str) -> Vec<Value> {
        let (status, _, bytes) = http(
            self.port,
            "GET",
            &format!("/v1/cards/{card}/inspector?project_id={project}"),
            None,
            &[],
            None,
        );
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&bytes));
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        body["events"].as_array().cloned().unwrap_or_default()
    }

    fn post(
        &self,
        path: &str,
        content_type: &str,
        extra: &[(&str, &str)],
        body: &[u8],
    ) -> (u16, String) {
        let (status, _, bytes) = http(
            self.port,
            "POST",
            path,
            Some(content_type),
            extra,
            Some(body),
        );
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    fn sigkill(&mut self) {
        let child = self.child.as_mut().unwrap();
        let pid = child.id();
        let status = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        let exit = child.wait().unwrap();
        assert_eq!(exit.signal(), Some(9), "{exit}");
    }

    fn output(&mut self) -> (String, String) {
        let stdout = self
            .stdout
            .take()
            .map(|h| h.join().unwrap_or_default())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|h| h.join().unwrap_or_default())
            .unwrap_or_default();
        (stdout, stderr)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
                let _ = child.wait();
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

fn http(
    port: u16,
    method: &str,
    path: &str,
    content_type: Option<&str>,
    extra: &[(&str, &str)],
    body: Option<&[u8]>,
) -> (u16, String, Vec<u8>) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(content_type) = content_type {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    if let Some(body) = body {
        stream.write_all(body).unwrap();
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(err) => panic!("{err}"),
        }
        if let Some(end) = find(&raw, b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&raw[..end]);
            if let Some(len) = content_length(&headers) {
                if raw.len() >= end + 4 + len {
                    break;
                }
            }
        }
    }
    let end = find(&raw, b"\r\n\r\n").unwrap_or(0);
    let headers = String::from_utf8_lossy(&raw[..end]).into_owned();
    let status: u16 = headers
        .split_whitespace()
        .nth(1)
        .unwrap_or("0")
        .parse()
        .unwrap_or(0);
    let body = if end == 0 {
        Vec::new()
    } else {
        raw[end + 4..].to_vec()
    };
    let len = content_length(&headers);
    let body = match len {
        Some(len) if body.len() >= len => body[..len].to_vec(),
        _ => body,
    };
    (status, headers, body)
}

fn content_length(headers: &str) -> Option<usize> {
    headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn pipe(mut reader: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = reader.read_to_string(&mut buf);
        buf
    })
}
