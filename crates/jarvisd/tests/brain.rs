//! The brain route serves the memory stub's fold.
//!
//! The daemon is the real `jarvisd` binary. Rows are written with the stub,
//! then read back over HTTP. An empty project does not grow neurons.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_memory::{
    BankScope, BrainFold, BrainFoldSource, LearnedMemory, LearnedSummary, LessonDraft,
    LessonRegister, LessonScope, LessonStatus, MemoryAdmin, StubStore,
};

#[test]
fn get_brain_returns_the_local_stub_fold_for_that_project_without_inventing_neurons() {
    let dir = TempDir::new("brain");
    let path = dir.path().join("memory.sqlite");
    let expected = {
        let store = StubStore::open(&path).expect("seed");
        store
            .open_bank(
                "amaris",
                &BankScope::Project {
                    project_id: "jarvis".into(),
                },
            )
            .expect("bank");
        store
            .retain_learned(LearnedSummary {
                org_id: "amaris".into(),
                project_id: "jarvis".into(),
                card_id: "card-1".into(),
                done: "kept a lesson".into(),
                failed: "the first build failed".into(),
                why: "the import was missing".into(),
                event_ids: vec!["e1".into()],
                ts_ms: 5,
            })
            .expect("learned");
        store
            .put_lesson(LessonDraft {
                id: "lesson-1".into(),
                source_run: "run-1".into(),
                scope: LessonScope {
                    project: Some("jarvis".into()),
                    ..LessonScope::default()
                },
                root_cause: "missing import".into(),
                evidence: "rustc error".into(),
                corrective_action: "add the import".into(),
                status: LessonStatus::Active,
                confidence_millis: 700,
                version: 1,
                date: "2026-12-06".into(),
                observations: 1,
                failures_in_prompt: 0,
            })
            .expect("lesson");
        store.brain_fold("amaris", "jarvis").expect("expected fold")
    };
    assert_eq!(expected.source, jarvis_memory::PersistenceKind::LocalStub);
    assert!(!expected.neurons.is_empty());

    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let served: BrainFold = daemon.brain("amaris", "jarvis");
    assert_eq!(served, expected);

    let empty: BrainFold = daemon.brain("amaris", "empty");
    assert_eq!(empty.source, jarvis_memory::PersistenceKind::LocalStub);
    assert!(empty.lobes.is_empty());
    assert!(empty.neurons.is_empty());
    assert!(empty.sparks.is_empty());
    assert!(empty.synapses.is_empty());

    let (status, body) = daemon.brain_raw("bad id", "jarvis");
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("error"), "{body}");
    assert!(!body.contains("local_stub"), "{body}");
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
        let port_arg = port.to_string();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port_arg, "--data-dir"])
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
        while start.elapsed() < Duration::from_secs(8) {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                panic!("jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
            match http(self.port, "GET", "/v1/health", None) {
                Ok((200, _, _)) => return,
                Ok((status, _, body)) => last = format!("{status} {body}"),
                Err(err) => last = err,
            }
            thread::sleep(Duration::from_millis(30));
        }
        self.kill_and_reap();
        let (stdout, stderr) = self.output();
        panic!("GET /v1/health failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    fn brain(&mut self, org_id: &str, project_id: &str) -> BrainFold {
        let (status, body) = self.brain_raw(org_id, project_id);
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap_or_else(|err| panic!("brain json ({err}): {body}"))
    }

    fn brain_raw(&mut self, org_id: &str, project_id: &str) -> (u16, String) {
        let path = format!(
            "/v1/orgs/{}/projects/{}/brain",
            encode(org_id),
            encode(project_id)
        );
        match http(self.port, "GET", &path, None) {
            Ok((status, _, body)) => (status, body),
            Err(err) => {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!("brain failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
            }
        }
    }

    fn output(&mut self) -> (String, String) {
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
        self.kill_and_reap();
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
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
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    let _ = body;
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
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
    let Some(header_end) = find_subsequence(raw, b"\r\n\r\n") else {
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

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-brain-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| panic!("create {}: {err}", path.display()));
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
