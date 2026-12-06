//! Sticky notes are an append-only log projected onto the board.
//! They do not move a card. A restart folds the same log.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

#[test]
fn placing_a_sticky_lists_it_on_the_board_and_leaves_the_lane_unchanged() {
    let dir = TempDir::new("place");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();

    let idea = daemon.post(
        "/v1/projects/alpha/commands",
        r#"{"action":"idea","org_id":"amaris","title":"Ship","card_id":"ship"}"#,
    );
    assert_eq!(idea.0, 201, "{}", idea.1);

    let placed = daemon.post(
        "/v1/projects/alpha/stickies",
        r#"{"op":"place","org_id":"amaris","text":"  hold the merge  ","card_id":"ship"}"#,
    );
    assert_eq!(placed.0, 201, "{}", placed.1);
    let board = daemon.board("alpha");
    let ideas = card_ids(&board, "ideas");
    assert_eq!(ideas, vec!["ship".to_owned()]);
    assert_eq!(board["stickies"][0]["text"], "hold the merge");
    assert_eq!(board["stickies"][0]["card_id"], "ship");
    assert_eq!(board["stickies"][0]["tone"], "wait");
    assert!(board["rejected"].as_array().unwrap().is_empty());

    let other = daemon.board("beta");
    assert_eq!(other["stickies"].as_array().unwrap().len(), 0);
    assert!(card_ids(&other, "ideas").is_empty());
}

#[test]
fn empty_text_is_rejected_and_stores_nothing() {
    let dir = TempDir::new("empty");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let rejected = daemon.post(
        "/v1/projects/alpha/stickies",
        r#"{"op":"place","org_id":"amaris","text":"   "}"#,
    );
    assert_eq!(rejected.0, 400, "{}", rejected.1);
    assert!(rejected.1.contains("empty"));
    let board = daemon.board("alpha");
    assert_eq!(board["stickies"].as_array().unwrap().len(), 0);
    let log = fs::read_to_string(dir.path().join("stickies.jsonl")).unwrap_or_default();
    assert!(log.trim().is_empty(), "{log}");
}

#[test]
fn editing_and_removing_a_sticky_replays_after_restart() {
    let dir = TempDir::new("replay");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let placed = daemon.post(
        "/v1/projects/alpha/stickies",
        r#"{"op":"place","org_id":"amaris","text":"hold the merge"}"#,
    );
    assert_eq!(placed.0, 201, "{}", placed.1);
    let id = daemon.board("alpha")["stickies"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let edited = daemon.post(
        "/v1/projects/alpha/stickies",
        &format!(
            r#"{{"op":"edit","org_id":"amaris","note_id":"{id}","text":"hold the merge today"}}"#
        ),
    );
    assert_eq!(edited.0, 201, "{}", edited.1);
    let moved = daemon.post(
        "/v1/projects/alpha/stickies",
        &format!(r#"{{"op":"move","org_id":"amaris","note_id":"{id}","x":120,"y":-4}}"#),
    );
    assert_eq!(moved.0, 201, "{}", moved.1);

    daemon.sigkill();
    let mut restarted = Daemon::spawn(dir.path());
    restarted.ready();
    let board = restarted.board("alpha");
    assert_eq!(board["stickies"][0]["text"], "hold the merge today");
    assert_eq!(board["stickies"][0]["x"].as_f64(), Some(72.0));
    assert_eq!(board["stickies"][0]["y"].as_f64(), Some(0.0));
    let ideas: Vec<&str> = board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|lane| lane["cards"].as_array().unwrap())
        .map(|card| card["id"].as_str().unwrap())
        .collect();
    assert!(
        ideas.is_empty(),
        "a sticky must not create a card: {ideas:?}"
    );

    let removed = restarted.post(
        "/v1/projects/alpha/stickies",
        &format!(r#"{{"op":"remove","org_id":"amaris","note_id":"{id}"}}"#),
    );
    assert_eq!(removed.0, 201, "{}", removed.1);
    assert_eq!(
        restarted.board("alpha")["stickies"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let log = fs::read_to_string(dir.path().join("stickies.jsonl")).unwrap();
    assert!(log.lines().count() >= 4, "{log}");
    assert!(log.contains("hold the merge"));
}

struct Daemon {
    port: u16,
    child: Option<Child>,
}

impl Daemon {
    fn spawn(data_dir: &Path) -> Self {
        let port = free_port();
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data_dir)
            .current_dir(data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn jarvisd");
        Self {
            port,
            child: Some(child),
        }
    }

    fn ready(&mut self) {
        let start = Instant::now();
        let mut last = String::from("not tried");
        while start.elapsed() < Duration::from_secs(5) {
            match http(self.port, "GET", "/v1/health", None) {
                Ok((200, body)) => {
                    assert!(body.contains("ok"), "{body}");
                    return;
                }
                Ok((status, body)) => last = format!("{status} {body}"),
                Err(err) => last = err,
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("jarvisd did not become ready: {last}");
    }

    fn post(&mut self, path: &str, body: &str) -> (u16, String) {
        http(self.port, "POST", path, Some(body.as_bytes())).unwrap_or_else(|err| {
            panic!("POST {path} failed: {err}");
        })
    }

    fn board(&mut self, project_id: &str) -> Value {
        let (status, raw) = http(
            self.port,
            "GET",
            &format!("/v1/projects/{project_id}/board"),
            None,
        )
        .unwrap_or_else(|err| panic!("board failed: {err}"));
        assert_eq!(status, 200, "{raw}");
        serde_json::from_str(&raw).unwrap_or_else(|err| panic!("board json ({err}): {raw}"))
    }

    fn sigkill(&mut self) {
        let child = self.child.as_mut().expect("child");
        let pid = child.id();
        let status = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status()
            .expect("kill");
        assert!(status.success());
        let _ = child.wait();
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
    }
}

fn card_ids(board: &Value, lane: &str) -> Vec<String> {
    board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|column| column["lane"] == lane)
        .unwrap()["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|card| card["id"].as_str().unwrap().to_owned())
        .collect()
}

fn free_port() -> u16 {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

fn http(port: u16, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, String), String> {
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
    let mut chunk = [0_u8; 8192];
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
    }
    let text = String::from_utf8(raw).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete response: {text:?}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .ok_or("missing status")?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    Ok((code, rest.to_owned()))
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("jarvis-stickies-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
