//! Acceptance tests for US-004. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. Health is a real HTTP call.
//! Daemons are killed when the test ends.

use std::collections::BTreeSet;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// New binary crate `jarvisd` (Tokio + Axum) binds `127.0.0.1:7341` by default; `--port` overrides
#[test]
fn new_binary_crate_jarvisd_tokio_axum_binds_127_0_0_1_7341_by_default_port_overrides() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(manifest_dir.join("Cargo.toml")).expect("crate manifest");
    assert!(
        manifest.contains("name = \"jarvisd\""),
        "crate is not jarvisd:\n{manifest}"
    );
    assert!(
        manifest.contains("axum") && manifest.contains("=0.8.9"),
        "axum is not pinned:\n{manifest}"
    );
    assert!(
        manifest.contains("tokio") && manifest.contains("=1.54.1"),
        "tokio is not pinned:\n{manifest}"
    );

    let lib_src = fs::read_to_string(manifest_dir.join("src/lib.rs")).expect("lib.rs");
    let main_src = fs::read_to_string(manifest_dir.join("src/main.rs")).expect("main.rs");
    assert!(
        lib_src.contains("Router::new"),
        "daemon routes are not built with Axum"
    );
    assert!(
        main_src.contains("#[tokio::main]"),
        "daemon is not a Tokio entry point"
    );

    let workspace = fs::read_to_string(manifest_dir.join("../../Cargo.toml")).expect("workspace");
    for member in [
        "crates/jarvisd",
        "crates/jarvis-store",
        "crates/jarvis-pty",
        "crates/jarvis-workspace",
    ] {
        assert!(
            workspace.contains(member),
            "workspace members missing {member}"
        );
    }

    let binary = env!("CARGO_BIN_EXE_jarvisd");
    assert!(
        binary.ends_with("/jarvisd"),
        "expected the jarvisd binary, got {binary}"
    );

    assert_eq!(
        jarvisd::listen_addr(None).to_string(),
        "127.0.0.1:7341",
        "default bind address"
    );

    let port = ephemeral_port();
    assert_ne!(port, 7341, "ephemeral port collided with the default");
    assert_eq!(
        jarvisd::listen_addr(Some(port)).to_string(),
        format!("127.0.0.1:{port}"),
        "--port must stay on 127.0.0.1"
    );

    let mut daemon = Daemon::spawn(&["--port", &port.to_string()]);
    daemon.wait_until_accepting(port);
    // The accept can succeed before /proc/net/tcp lists the listen socket.
    let addrs = wait_for_listen(daemon.id(), &format!("127.0.0.1:{port}"));
    assert_eq!(
        addrs,
        vec![format!("127.0.0.1:{port}")],
        "--port did not override the listen port"
    );
    assert!(
        addrs.iter().all(|addr| addr.starts_with("127.0.0.1:")),
        "daemon bound something other than 127.0.0.1: {addrs:?}"
    );
    assert!(
        listening_v6(daemon.id()).is_empty(),
        "daemon must not listen on IPv6"
    );
    // Decoder check against a known /proc/net/tcp line (127.0.0.1:35993).
    assert_eq!(
        decode_v4("0100007F:8C99").as_deref(),
        Some("127.0.0.1:35993")
    );
}

/// Given the daemon is running, When `GET /v1/health` is called, Then it returns 200 with `{"status":"ok","version":"<crate version>"}`
#[test]
fn given_the_daemon_is_running_when_get_v1_health_is_called_then_it_returns_200_with_status_ok_and_version_crate_version(
) {
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(version, "0.1.0", "crate version");

    let port = ephemeral_port();
    let mut daemon = Daemon::spawn(&["--port", &port.to_string()]);
    daemon.wait_until_accepting(port);

    let (status, headers, body) = wait_health(port, &mut daemon);
    assert_eq!(status, 200, "headers:\n{headers}\nbody:\n{body}");
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "content type:\n{headers}"
    );
    assert_eq!(
        body,
        format!(r#"{{"status":"ok","version":"{version}"}}"#),
        "health body was not the crate version from the running server"
    );
}

/// Given the port is taken, When the daemon starts, Then it exits with code 2 and prints `port 7341 in use`
#[test]
fn given_the_port_is_taken_when_the_daemon_starts_then_it_exits_with_code_2_and_prints_port_7341_in_use(
) {
    let holder = match TcpListener::bind((Ipv4Addr::LOCALHOST, 7341)) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!(
                "skipping: port 7341 is already in use, so this test cannot bind 127.0.0.1:7341 first ({err})"
            );
            return;
        }
    };
    let bound = holder.local_addr().expect("bound address");
    assert_eq!(bound.ip(), Ipv4Addr::LOCALHOST);
    assert_eq!(bound.port(), 7341);

    // No `--port`: the binary must try the default port 7341.
    let mut daemon = Daemon::spawn(&[]);
    let status = daemon.wait_for_exit(Duration::from_secs(5));
    let (stdout, stderr) = daemon.output();
    assert_eq!(
        status.code(),
        Some(2),
        "exit status {status}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let printed = format!("{stdout}{stderr}");
    assert!(
        printed.contains("port 7341 in use"),
        "missing `port 7341 in use`\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    drop(daemon);
    drop(holder);
    match TcpListener::bind((Ipv4Addr::LOCALHOST, 7341)) {
        Ok(released) => drop(released),
        Err(err) => panic!("port 7341 was not released after the daemon exited ({err})"),
    }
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

    fn id(&self) -> u32 {
        self.child.as_ref().expect("child").id()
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
            let connect_err = match TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_millis(200),
            ) {
                Ok(_) => return,
                Err(err) => err,
            };
            if start.elapsed() > Duration::from_secs(5) {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd did not listen on 127.0.0.1:{port} ({connect_err})\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for_exit(&mut self, limit: Duration) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.try_wait() {
                return status;
            }
            if start.elapsed() > limit {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                let secs = limit.as_secs();
                panic!("jarvisd did not exit within {secs}s\nstdout:\n{stdout}\nstderr:\n{stderr}");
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

    fn try_wait(&mut self) -> Option<ExitStatus> {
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

fn ephemeral_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

fn wait_health(port: u16, daemon: &mut Daemon) -> (u16, String, String) {
    let start = Instant::now();
    let mut last_err = String::from("not tried");
    while start.elapsed() < Duration::from_secs(5) {
        if daemon.try_wait().is_some() {
            let (stdout, stderr) = daemon.output();
            panic!("jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}");
        }
        match http_get(port, "/v1/health") {
            Ok(response) => return response,
            Err(err) => last_err = err,
        }
        thread::sleep(Duration::from_millis(20));
    }
    daemon.kill_and_reap();
    let (stdout, stderr) = daemon.output();
    panic!("GET /v1/health failed ({last_err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
}

fn http_get(port: u16, path: &str) -> Result<(u16, String, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 512];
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

fn wait_for_listen(pid: u32, expected: &str) -> Vec<String> {
    let start = Instant::now();
    loop {
        let addrs = listening_v4(pid);
        if addrs.iter().any(|addr| addr == expected) || start.elapsed() > Duration::from_secs(2) {
            return addrs;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn listening_v4(pid: u32) -> Vec<String> {
    let inodes = socket_inodes(pid);
    let table = fs::read_to_string("/proc/net/tcp").expect("read /proc/net/tcp");
    let mut addrs = Vec::new();
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || fields[3] != "0A" {
            continue;
        }
        if !inodes.contains(fields[9]) {
            continue;
        }
        if let Some(addr) = decode_v4(fields[1]) {
            addrs.push(addr);
        }
    }
    addrs.sort();
    addrs
}

fn listening_v6(pid: u32) -> Vec<String> {
    let inodes = socket_inodes(pid);
    let Ok(table) = fs::read_to_string("/proc/net/tcp6") else {
        return Vec::new();
    };
    let mut addrs = Vec::new();
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || fields[3] != "0A" {
            continue;
        }
        if inodes.contains(fields[9]) {
            addrs.push(fields[1].to_owned());
        }
    }
    addrs
}

fn socket_inodes(pid: u32) -> BTreeSet<String> {
    let mut inodes = BTreeSet::new();
    let dir = format!("/proc/{pid}/fd");
    let entries = fs::read_dir(&dir).unwrap_or_else(|err| panic!("read {dir}: {err}"));
    for entry in entries {
        let entry = entry.expect("fd entry");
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

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}
