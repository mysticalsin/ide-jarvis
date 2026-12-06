//! Acceptance tests for US-005. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. The SQLite log is a temp directory
//! passed as `JARVIS_DATA_DIR`. Daemons are killed when the test ends.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use jarvis_events::EventKind;
use jarvis_store::EventStore;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const ORG_TOKENS: &str = "alpha=org-a,beta=org-b";

/// `POST /v1/events` validates the JSON body against schema/events.schema.json, stores it via `jarvis_store::EventStore::append`, applies it with `jarvis_board::Board::apply`, and returns 201. When the board returns `Err(Rejection)`, return 409 with the rejection name in the JSON body and do not store the event.
#[tokio::test]
async fn post_v1_events_validates_against_schema_stores_via_event_store_append_applies_with_board_apply_and_returns_201_rejection_is_409_and_is_not_stored(
) {
    let mut daemon = Daemon::spawn();
    daemon.wait_ready().await;

    let missing_card = json!({
        "id": "bad-schema",
        "seq": 1,
        "ts_ms": 0,
        "org_id": "org-a",
        "project_id": "jarvis",
        "kind": {"type": "idea_captured", "title": "no card"}
    });
    let (status, body) = post(&daemon, Some("alpha"), &missing_card).await;
    assert_eq!(status, 400, "{body}");
    assert!(
        !log_path(&daemon).exists(),
        "schema failure must not create the event log"
    );

    let not_json = "{";
    let (status, body) = post_raw(&daemon, Some("alpha"), not_json).await;
    assert_eq!(status, 400, "{body}");
    assert!(!log_path(&daemon).exists());

    let (status, body) = post(&daemon, Some("alpha"), &idea("e1", "card-1", "org-a", 1)).await;
    assert_eq!(status, 201, "{body}");
    let created: Value = serde_json::from_str(&body).expect("201 body");
    assert_eq!(created["id"], "e1");

    let stored = read_card(&daemon, "card-1");
    assert_eq!(stored.len(), 1, "accepted event was not appended");
    assert_eq!(stored[0].id, "e1");
    assert_eq!(stored[0].corr.org_id, "org-a");
    assert!(matches!(stored[0].kind, EventKind::IdeaCaptured { .. }));

    // spec_approved is legal only after the board has applied the idea.
    let (status, body) = post(
        &daemon,
        Some("alpha"),
        &spec_approved("e2", "card-1", "org-a", 2),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(read_card(&daemon, "card-1").len(), 2);

    let (status, body) = post(&daemon, Some("alpha"), &idea("e3", "card-1", "org-a", 3)).await;
    assert_eq!(status, 409, "{body}");
    let rejected: Value = serde_json::from_str(&body).expect("409 body");
    assert_eq!(rejected["rejection"], "DuplicateIdea");
    let after_reject = read_card(&daemon, "card-1");
    assert_eq!(after_reject.len(), 2, "rejected event was stored");
    assert!(after_reject.iter().all(|event| event.id != "e3"));

    let (status, body) = post(
        &daemon,
        Some("alpha"),
        &task_ready("e4", "missing-card", "org-a", 1),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    let rejected: Value = serde_json::from_str(&body).expect("409 body");
    assert_eq!(rejected["rejection"], "UnknownCard");
    assert!(
        read_card(&daemon, "missing-card").is_empty(),
        "UnknownCard was stored"
    );
}

/// `GET /v1/events/stream` is a WebSocket that pushes each stored event and each rejection to subscribers.
#[tokio::test]
async fn get_v1_events_stream_is_a_websocket_that_pushes_each_stored_event_and_each_rejection_to_subscribers(
) {
    let mut daemon = Daemon::spawn();
    daemon.wait_ready().await;
    let mut first = connect(&daemon).await;
    let mut second = connect(&daemon).await;

    let (status, body) = post(
        &daemon,
        Some("alpha"),
        &idea("e-stream", "card-stream", "org-a", 1),
    )
    .await;
    assert_eq!(status, 201, "{body}");

    let left = next_json(&mut first).await;
    let right = next_json(&mut second).await;
    assert_eq!(left["id"], "e-stream");
    assert_eq!(right["id"], "e-stream");
    assert_eq!(left["kind"]["type"], "idea_captured");
    assert_eq!(right["card_id"], "card-stream");
    assert_eq!(read_card(&daemon, "card-stream").len(), 1);

    let (status, body) = post(
        &daemon,
        Some("alpha"),
        &task_ready("e-reject", "no-such-card", "org-a", 1),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    let rejected: Value = serde_json::from_str(&body).expect("409 body");
    assert_eq!(rejected["rejection"], "UnknownCard");

    let left = next_json(&mut first).await;
    let right = next_json(&mut second).await;
    assert_eq!(left["rejection"], "UnknownCard");
    assert_eq!(right["rejection"], "UnknownCard");
    assert_eq!(left["id"], "e-reject");
    assert_eq!(right["id"], "e-reject");
    assert!(read_card(&daemon, "no-such-card").is_empty());
}

/// Given a subscriber connected, When an event is posted, Then the subscriber receives it within 250 ms.
#[tokio::test]
async fn given_a_subscriber_connected_when_an_event_is_posted_then_the_subscriber_receives_it_within_250_ms(
) {
    let mut daemon = Daemon::spawn();
    daemon.wait_ready().await;
    let socket = connect(&daemon).await;
    let seen = Arc::new(Mutex::new(HashMap::<String, Instant>::new()));
    let recorded = Arc::clone(&seen);
    let socket = Arc::new(AsyncMutex::new(socket));
    let reader_socket = Arc::clone(&socket);
    let reader = tokio::spawn(async move {
        let mut socket = reader_socket.lock().await;
        while let Some(message) = socket.next().await {
            let message = message.expect("websocket frame");
            let Message::Text(text) = message else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(text.as_str()) else {
                continue;
            };
            let Some(id) = value.get("id").and_then(Value::as_str) else {
                continue;
            };
            recorded
                .lock()
                .expect("seen map")
                .entry(id.to_owned())
                .or_insert_with(Instant::now);
        }
    });
    tokio::task::yield_now().await;

    let mut samples = Vec::with_capacity(100);
    for n in 0..100 {
        let id = format!("lat-{n}");
        let started = Instant::now();
        let (status, body) = post(
            &daemon,
            Some("alpha"),
            &idea(&id, &format!("card-{n}"), "org-a", 1),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let arrived = wait_seen(&seen, &id).await;
        let latency = arrived
            .checked_duration_since(started)
            .expect("arrival preceded the post");
        samples.push(latency);
    }

    let p95 = percentile_95(&mut samples);
    let p95_ms = p95.as_secs_f64() * 1_000.0;
    let min_ms = samples.first().expect("min").as_secs_f64() * 1_000.0;
    let max_ms = samples.last().expect("max").as_secs_f64() * 1_000.0;
    println!(
        "measured p95_ms={p95_ms:.3} min_ms={min_ms:.3} max_ms={max_ms:.3} n={}",
        samples.len()
    );
    assert_eq!(samples.len(), 100);
    assert!(
        p95 < Duration::from_millis(250),
        "measured p95 {p95_ms:.3} ms is not under 250 ms"
    );

    for n in 0..100 {
        let rows = read_card(&daemon, &format!("card-{n}"));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, format!("lat-{n}"));
    }
    reader.abort();
}

/// Given an event whose `org_id` is B, posted with a token bound to org A, When processed, Then the response is 404 and nothing is stored.
#[tokio::test]
async fn given_an_event_whose_org_id_is_b_posted_with_a_token_bound_to_org_a_when_processed_then_the_response_is_404_and_nothing_is_stored(
) {
    let mut daemon = Daemon::spawn();
    daemon.wait_ready().await;
    let event_b = idea("e-b", "card-b", "org-b", 1);

    let (status, body) = post(&daemon, None, &event_b).await;
    assert_eq!(status, 401, "{body}");
    assert!(!log_path(&daemon).exists(), "missing token stored an event");

    let (status, body) = post(&daemon, Some("unknown-token"), &event_b).await;
    assert_eq!(status, 401, "{body}");
    assert!(!log_path(&daemon).exists(), "unknown token stored an event");

    let (status, body) = post(&daemon, Some("alpha"), &event_b).await;
    assert_eq!(status, 404, "{body}");
    assert!(!log_path(&daemon).exists(), "org mismatch stored an event");

    let (status, body) = post(&daemon, Some("alpha"), &idea("e-a", "card-a", "org-a", 1)).await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(read_card(&daemon, "card-a").len(), 1);

    let (status, body) = post(&daemon, Some("alpha"), &event_b).await;
    assert_eq!(status, 404, "{body}");
    assert!(
        read_card(&daemon, "card-b").is_empty(),
        "org-b event was stored with the org-a token"
    );
    assert_eq!(read_card(&daemon, "card-a").len(), 1);

    let (status, body) = post(&daemon, Some("beta"), &event_b).await;
    assert_eq!(status, 201, "{body}");
    let stored = read_card(&daemon, "card-b");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].corr.org_id, "org-b");
}

struct Daemon {
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
    data_dir: PathBuf,
    port: u16,
}

impl Daemon {
    /// Start `jarvisd` on a port this process owns.
    ///
    /// The port is chosen by binding `0` and then releasing it. Another test
    /// can bind that port before this child does. `wait_ready` would then talk
    /// to the other daemon, whose log is not `JARVIS_DATA_DIR`, and a 201
    /// would leave this directory empty.
    fn spawn() -> Self {
        for _ in 0..40 {
            let mut daemon = Self::start();
            if daemon.wait_until_this_process_listens() {
                return daemon;
            }
        }
        panic!("jarvisd did not bind a port owned by the spawned process");
    }

    fn start() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let data_dir =
            std::env::temp_dir().join(format!("jarvisd-us005-{}-{n}-{nanos}", std::process::id()));
        fs::create_dir_all(&data_dir).expect("create temp data dir");
        assert!(
            data_dir.starts_with(std::env::temp_dir()),
            "data dir is not a temp dir: {}",
            data_dir.display()
        );

        let port = ephemeral_port();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string()])
            .env("JARVIS_DATA_DIR", &data_dir)
            .env("JARVIS_ORG_TOKENS", ORG_TOKENS)
            .current_dir(&data_dir)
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
            data_dir,
            port,
        }
    }

    fn wait_until_this_process_listens(&mut self) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if self.exited() {
                return false;
            }
            let connected = std::net::TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
                Duration::from_millis(50),
            )
            .is_ok();
            if connected && self.owns_listen_port() {
                return true;
            }
            if connected && start.elapsed() > Duration::from_millis(400) {
                return false;
            }
            thread::sleep(Duration::from_millis(15));
        }
        false
    }

    /// `true` when this child's listen socket is `127.0.0.1:{port}`.
    ///
    /// Without `/proc/net/tcp` the check cannot tell processes apart, so a
    /// successful connect is accepted.
    fn owns_listen_port(&self) -> bool {
        let Some(pid) = self.child.as_ref().map(Child::id) else {
            return false;
        };
        let Ok(table) = fs::read_to_string("/proc/net/tcp") else {
            return true;
        };
        let inodes = socket_inodes(pid);
        let want = format!("127.0.0.1:{}", self.port);
        for line in table.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 10 || fields[3] != "0A" || !inodes.contains(fields[9]) {
                continue;
            }
            if decode_v4(fields[1]).as_deref() == Some(want.as_str()) {
                return true;
            }
        }
        false
    }

    async fn wait_ready(&mut self) {
        let start = Instant::now();
        let mut last;
        loop {
            if self.exited() {
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd exited before listening on {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                    self.port
                );
            }
            last = match timeout(
                Duration::from_millis(200),
                TcpStream::connect(("127.0.0.1", self.port)),
            )
            .await
            {
                Ok(Ok(_)) => return,
                Ok(Err(err)) => err.to_string(),
                Err(_) => "connect timed out".to_owned(),
            };
            if start.elapsed() > Duration::from_secs(5) {
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd did not listen on {}: {last}\nstdout:\n{stdout}\nstderr:\n{stderr}",
                    self.port
                );
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn exited(&mut self) -> bool {
        self.child
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten())
            .is_some()
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout = self
            .stdout
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        (stdout, stderr)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_dir_all(&self.data_dir);
    }
}

fn ephemeral_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn socket_inodes(pid: u32) -> BTreeSet<String> {
    let mut inodes = BTreeSet::new();
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return inodes;
    };
    for entry in entries.flatten() {
        let Ok(target) = fs::read_link(entry.path()) else {
            continue;
        };
        let text = target.to_string_lossy();
        if let Some(inode) = text
            .strip_prefix("socket:[")
            .and_then(|rest| rest.strip_suffix(']'))
        {
            inodes.insert(inode.to_owned());
        }
    }
    inodes
}

fn decode_v4(local: &str) -> Option<String> {
    let (ip_hex, port_hex) = local.split_once(':')?;
    let ip = u32::from_str_radix(ip_hex, 16).ok()?;
    let octets = ip.to_le_bytes();
    let port = u16::from_str_radix(port_hex, 16).ok()?;
    Some(format!(
        "{}.{}.{}.{}:{port}",
        octets[0], octets[1], octets[2], octets[3]
    ))
}

fn log_path(daemon: &Daemon) -> PathBuf {
    daemon.data_dir.join("events.sqlite")
}

fn read_card(daemon: &Daemon, card_id: &str) -> Vec<jarvis_events::Envelope> {
    let path = log_path(daemon);
    if !path.exists() {
        return Vec::new();
    }
    let store = EventStore::open(&path).expect("open event log");
    store.read(card_id).expect("read card")
}

fn idea(id: &str, card: &str, org: &str, seq: u64) -> Value {
    json!({
        "id": id,
        "seq": seq,
        "ts_ms": 0,
        "org_id": org,
        "project_id": "jarvis",
        "card_id": card,
        "kind": {"type": "idea_captured", "title": card}
    })
}

fn spec_approved(id: &str, card: &str, org: &str, seq: u64) -> Value {
    json!({
        "id": id,
        "seq": seq,
        "ts_ms": 1,
        "org_id": org,
        "project_id": "jarvis",
        "card_id": card,
        "kind": {"type": "spec_approved", "spec_ref": "openspec/x", "size": "s"}
    })
}

fn task_ready(id: &str, card: &str, org: &str, seq: u64) -> Value {
    json!({
        "id": id,
        "seq": seq,
        "ts_ms": 2,
        "org_id": org,
        "project_id": "jarvis",
        "card_id": card,
        "kind": {"type": "task_ready"}
    })
}

async fn post(daemon: &Daemon, token: Option<&str>, body: &Value) -> (u16, String) {
    post_raw(daemon, token, &body.to_string()).await
}

async fn post_raw(daemon: &Daemon, token: Option<&str>, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", daemon.port))
        .await
        .expect("connect");
    let mut head = format!(
        "POST /v1/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        daemon.port,
        body.len()
    );
    if let Some(token) = token {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.expect("write head");
    stream.write_all(body.as_bytes()).await.expect("write body");
    let mut raw = Vec::new();
    timeout(Duration::from_secs(5), stream.read_to_end(&mut raw))
        .await
        .expect("response timeout")
        .expect("read response");
    parse_http(&raw)
}

fn parse_http(raw: &[u8]) -> (u16, String) {
    let text = String::from_utf8_lossy(raw);
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("incomplete HTTP response: {text}"));
    let status_line = head.lines().next().expect("status line");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse::<u16>()
        .expect("status code number");
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        assert!(
            bytes.len() >= len,
            "short body: have {} want {len}",
            bytes.len()
        );
        String::from_utf8_lossy(&bytes[..len]).into_owned()
    } else {
        rest.to_owned()
    };
    (code, body)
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

async fn connect(
    daemon: &Daemon,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>> {
    let url = format!("ws://127.0.0.1:{}/v1/events/stream", daemon.port);
    let mut last = String::from("not tried");
    for _ in 0..50 {
        match connect_async(&url).await {
            Ok((socket, _)) => return socket,
            Err(err) => {
                last = err.to_string();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
    panic!("websocket {url}: {last}");
}

async fn next_json(
    socket: &mut tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            panic!("timed out waiting for a websocket message");
        }
        match timeout(left, socket.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                return serde_json::from_str(text.as_str()).expect("json frame");
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)))) => {}
            Ok(Some(Ok(Message::Binary(bytes)))) => {
                return serde_json::from_slice(&bytes).expect("json binary frame");
            }
            Ok(Some(Ok(Message::Close(_)))) => panic!("websocket closed"),
            Ok(Some(Err(err))) => panic!("websocket error: {err}"),
            Ok(None) => panic!("websocket ended"),
            Err(_) => panic!("timed out waiting for a websocket message"),
        }
    }
}

async fn wait_seen(seen: &Mutex<HashMap<String, Instant>>, id: &str) -> Instant {
    let start = Instant::now();
    loop {
        if let Some(arrived) = seen.lock().expect("seen map").get(id).copied() {
            return arrived;
        }
        if start.elapsed() > Duration::from_secs(2) {
            panic!("subscriber did not receive {id}");
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Nearest-rank p95 of the measured samples. The limit is the acceptance
/// criterion; the value itself comes from the samples.
fn percentile_95(samples: &mut [Duration]) -> Duration {
    assert!(!samples.is_empty(), "no latency samples");
    samples.sort_unstable();
    let rank = samples.len().saturating_mul(95).div_ceil(100);
    samples[rank.saturating_sub(1)]
}
