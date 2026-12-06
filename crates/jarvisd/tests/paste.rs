//! Clipboard paste into the board and a spec file.
//!
//! Each test name is the acceptance criterion. The daemon is the real
//! `jarvisd` binary. Events are the rows in the event log.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{EventKind, TaskSize};
use serde_json::{json, Value};

/// Pasting text on the board creates `idea_captured` whose title is the first line of the clipboard.
#[test]
fn pasting_text_on_the_board_creates_idea_captured_whose_title_is_the_first_line_of_the_clipboard()
{
    let dir = TempDir::new("idea");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let pasted = daemon.paste(
        "jarvis",
        json!({"action": "paste", "org_id": "amaris", "text": "Clipboard idea\n"}),
    );
    assert_eq!(pasted.status, 201, "{}", pasted.body);
    assert_eq!(pasted.json["card_id"], "clipboard-idea");
    assert!(pasted.json["spec_ref"].is_null());
    assert_eq!(pasted.json["wrote_spec"], false);

    let events = read_events(dir.path(), "clipboard-idea");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        events[0].kind,
        EventKind::IdeaCaptured {
            title: "Clipboard idea".into(),
        }
    );
    let board = daemon.board("jarvis");
    let card = card(&board, "ideas", "clipboard-idea");
    assert_eq!(card["title"], "Clipboard idea");
}

/// Pasting a spec document writes it under `specs/` or `openspec/changes/` and emits `spec_approved` with size S, M, or L and the spec's touched paths.
#[test]
fn pasting_a_spec_document_writes_it_and_emits_spec_approved_with_size_and_touched_paths() {
    let dir = TempDir::new("spec");
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let text = "# Paste spec\nsize: L\n\ntouched-paths:\n- src/paste.rs\n\nThe board accepts a pasted spec.\n";
    let pasted = daemon.paste(
        "jarvis",
        json!({
            "action": "paste",
            "org_id": "amaris",
            "repo_path": repo,
            "text": text,
        }),
    );
    assert_eq!(pasted.status, 201, "{}", pasted.body);
    assert_eq!(pasted.json["spec_ref"], "specs/paste-spec.md");
    assert_eq!(pasted.json["wrote_spec"], true);
    let written = fs::read_to_string(repo.join("specs/paste-spec.md")).expect("spec file");
    assert!(written.contains("The board accepts a pasted spec."));
    let events = read_events(dir.path(), "paste-spec");
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(matches!(
        &events[0].kind,
        EventKind::IdeaCaptured { title } if title == "Paste spec"
    ));
    match &events[1].kind {
        EventKind::SpecApproved {
            spec_ref,
            size,
            touched_paths,
        } => {
            assert_eq!(spec_ref, "specs/paste-spec.md");
            assert_eq!(*size, TaskSize::L);
            assert_eq!(touched_paths, &vec!["src/paste.rs".to_owned()]);
        }
        other => panic!("expected spec_approved, got {other:?}"),
    }
    let board = daemon.board("jarvis");
    let card = card(&board, "specced", "paste-spec");
    assert_eq!(card["spec_ref"], "specs/paste-spec.md");
    assert_eq!(card["size"], "l");

    let existing = repo.join("openspec/changes/kept.md");
    fs::create_dir_all(existing.parent().unwrap()).unwrap();
    fs::write(&existing, "# kept\n").unwrap();
    let clash = daemon.paste(
        "jarvis",
        json!({
            "action": "paste",
            "org_id": "amaris",
            "repo_path": repo,
            "text": "# Kept\nspec: openspec/changes/kept.md\n\nDifferent body.\n",
        }),
    );
    assert_eq!(clash.status, 409, "{}", clash.body);
    assert!(clash.body.contains("spec file already exists"));
    assert_eq!(fs::read_to_string(&existing).unwrap(), "# kept\n");
    assert!(
        read_events(dir.path(), "kept").is_empty(),
        "a refused overwrite must not emit an event"
    );
}

/// Given a spec document pasted with no repo connected, When the board accepts the paste, Then `idea_captured` is stored and `spec_approved` is not.
#[test]
fn pasting_a_spec_document_with_no_repo_stores_the_idea_and_does_not_approve_a_spec() {
    let dir = TempDir::new("norepo");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let pasted = daemon.paste(
        "jarvis",
        json!({
            "action": "paste",
            "org_id": "amaris",
            "text": "# Offline spec\n\nBody that cannot be written.\n",
        }),
    );
    assert_eq!(pasted.status, 201, "{}", pasted.body);
    assert_eq!(pasted.json["spec_error"], "no repo connected");
    assert!(pasted.json["spec_ref"].is_null());
    let events = read_events(dir.path(), "offline-spec");
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(matches!(events[0].kind, EventKind::IdeaCaptured { .. }));
    let board = daemon.board("jarvis");
    let _card = card(&board, "ideas", "offline-spec");
}

/// Given a pasted spec path that does not exist in the repo, then the response is `spec file not found` and no event is emitted.
#[test]
fn pasting_a_missing_spec_path_reports_spec_file_not_found_and_emits_no_event() {
    let dir = TempDir::new("missing");
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let pasted = daemon.paste(
        "jarvis",
        json!({
            "action": "paste",
            "org_id": "amaris",
            "repo_path": repo,
            "text": "specs/missing.md\n",
        }),
    );
    assert_eq!(pasted.status, 400, "{}", pasted.body);
    assert!(
        pasted.body.contains("spec file not found"),
        "{}",
        pasted.body
    );
    assert!(read_events(dir.path(), "missing").is_empty());
    let board = daemon.board("jarvis");
    assert!(card_ids(&board, "ideas").is_empty());
    assert!(card_ids(&board, "specced").is_empty());
}

/// A pasted spec path outside `openspec/changes/` and `specs/`, or containing `..`, is rejected and writes no file and emits no event.
#[test]
fn a_pasted_spec_path_outside_the_allowed_prefixes_or_with_dotdot_is_rejected() {
    let dir = TempDir::new("escape");
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    for text in [
        "../secret",
        "spec: README.md\n\nBody.\n",
        "specs/../../secret.md",
    ] {
        let pasted = daemon.paste(
            "jarvis",
            json!({
                "action": "paste",
                "org_id": "amaris",
                "repo_path": repo,
                "text": text,
            }),
        );
        assert_eq!(pasted.status, 400, "{text}: {}", pasted.body);
        assert!(
            pasted
                .body
                .contains("spec path must be under openspec/changes/ or specs/"),
            "{text}: {}",
            pasted.body
        );
    }
    assert!(read_card_ids(dir.path()).is_empty(), "no event");
    assert!(!repo.join("secret").exists());
    assert!(!dir.path().join("secret").exists());
    assert!(!repo.join("secret.md").exists());
}

/// Pasting a spec onto an existing idea approves that card and does not capture a second idea.
#[test]
fn pasting_a_spec_onto_an_existing_idea_approves_that_card_and_does_not_capture_a_second_idea() {
    let dir = TempDir::new("onto");
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join("openspec/changes")).unwrap();
    let ship = repo.join("openspec/changes/ship.md");
    let original = "# ship\n\ntouched-paths:\n- src/a.rs\n- src/b.rs\n";
    fs::write(&ship, original).unwrap();
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let idea = daemon.paste(
        "jarvis",
        json!({"action": "paste", "org_id": "amaris", "repo_path": repo, "text": "Hold for spec"}),
    );
    assert_eq!(idea.status, 201, "{}", idea.body);
    assert_eq!(idea.json["card_id"], "hold-for-spec");

    let approved = daemon.paste(
        "jarvis",
        json!({
            "action": "paste",
            "org_id": "amaris",
            "repo_path": repo,
            "card_id": "hold-for-spec",
            "text": "openspec/changes/ship.md\nsize: S\n",
        }),
    );
    assert_eq!(approved.status, 201, "{}", approved.body);
    assert_eq!(approved.json["spec_ref"], "openspec/changes/ship.md");
    assert_eq!(approved.json["wrote_spec"], false);
    assert!(approved.json.get("idea_id").is_none());
    assert_eq!(fs::read_to_string(&ship).unwrap(), original);

    let events = read_events(dir.path(), "hold-for-spec");
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(matches!(events[0].kind, EventKind::IdeaCaptured { .. }));
    match &events[1].kind {
        EventKind::SpecApproved {
            spec_ref,
            size,
            touched_paths,
        } => {
            assert_eq!(spec_ref, "openspec/changes/ship.md");
            assert_eq!(*size, TaskSize::S);
            assert_eq!(
                touched_paths,
                &vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()]
            );
        }
        other => panic!("expected spec_approved, got {other:?}"),
    }
    let board = daemon.board("jarvis");
    assert_eq!(card_ids(&board, "ideas"), Vec::<String>::new());
    let card = card(&board, "specced", "hold-for-spec");
    assert_eq!(card["spec_ref"], "openspec/changes/ship.md");
    assert_eq!(read_card_ids(dir.path()), vec!["hold-for-spec".to_owned()]);
}

struct Pasted {
    status: u16,
    body: String,
    json: Value,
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
        let stdout = pipe_to_string(child.stdout.take().expect("stdout"));
        let stderr = pipe_to_string(child.stderr.take().expect("stderr"));
        Self {
            port,
            child: Some(child),
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }

    fn ready(&mut self) {
        let start = Instant::now();
        let mut last = String::from("not tried");
        while start.elapsed() < Duration::from_secs(15) {
            match http(self.port, "GET", "/v1/health", None) {
                Ok((200, _, _)) => return,
                Ok((status, _, body)) => last = format!("{status} {body}"),
                Err(err) => last = err,
            }
            thread::sleep(Duration::from_millis(30));
        }
        self.kill_and_reap();
        panic!("health failed ({last})");
    }

    fn paste(&mut self, project: &str, body: Value) -> Pasted {
        let raw = serde_json::to_vec(&body).unwrap();
        let path = format!("/v1/projects/{project}/commands");
        let (status, _, text) = http(self.port, "POST", &path, Some(&raw)).unwrap_or_else(|err| {
            panic!("paste failed: {err}");
        });
        let json = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
        Pasted {
            status,
            body: text,
            json,
        }
    }

    fn board(&mut self, project: &str) -> Value {
        let path = format!("/v1/projects/{project}/board");
        let (status, _, text) = http(self.port, "GET", &path, None).expect("board");
        assert_eq!(status, 200, "{text}");
        serde_json::from_str(&text).expect("board json")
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
        self.kill_and_reap();
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn read_events(data_dir: &Path, card_id: &str) -> Vec<jarvis_events::Envelope> {
    let store = jarvis_store::EventStore::open(data_dir.join("events.sqlite")).expect("open log");
    store.read(card_id).expect("read card")
}

fn read_card_ids(data_dir: &Path) -> Vec<String> {
    let store = jarvis_store::EventStore::open(data_dir.join("events.sqlite")).expect("open log");
    store.card_ids().expect("card ids")
}

fn card<'a>(board: &'a Value, lane: &str, id: &str) -> &'a Value {
    find_lane(board, lane)["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .find(|card| card["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in {lane}: {board}"))
}

fn card_ids(board: &Value, lane: &str) -> Vec<String> {
    find_lane(board, lane)["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|card| card["id"].as_str().unwrap().to_owned())
        .collect()
}

fn find_lane<'a>(board: &'a Value, lane: &str) -> &'a Value {
    board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find(|item| item["lane"] == lane)
        .unwrap_or_else(|| panic!("missing lane {lane}"))
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
) -> Result<(u16, String, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if let Some(body) = body {
        head.push_str("Content-Type: application/json\r\n");
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|err| err.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if raw.is_empty() {
                    return Err(err.to_string());
                }
                break;
            }
            Err(err) => return Err(err.to_string()),
        }
        if response_complete(&raw) {
            break;
        }
    }
    parse_http(&raw)
}

fn response_complete(raw: &[u8]) -> bool {
    let Some(header_end) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
}

fn parse_http(raw: &[u8]) -> Result<(u16, String, String), String> {
    let text = String::from_utf8(raw.to_vec()).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete HTTP response: {text:?}"))?;
    let status_line = head.lines().next().ok_or("missing status line")?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or("missing status code")?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((code, head.to_owned(), body))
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

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-paste-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
