//! Start `jarvisd` when nothing is already listening, or attach to the one that is.
//!
//! The desktop shell uses this so a second client does not launch a second daemon.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use crate::DEFAULT_PORT;

pub struct DaemonSession {
    port: u16,
    child: Mutex<Option<Child>>,
}

impl DaemonSession {
    pub fn port(&self) -> u16 {
        self.port
    }

    /// `true` when this call started the process. `false` when a daemon was already up.
    pub fn spawned(&self) -> bool {
        self.child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }
}

impl Drop for DaemonSession {
    fn drop(&mut self) {
        if let Some(child) = self
            .child
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_mut()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Probe `127.0.0.1:port`. If `/v1/health` is already ok, attach. Otherwise spawn `bin`.
pub fn ensure_daemon(bin: &Path, port: u16) -> Result<DaemonSession, String> {
    if health_ok(port) {
        return Ok(DaemonSession {
            port,
            child: Mutex::new(None),
        });
    }
    let child = Command::new(bin)
        .args(["--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("cannot start {}: {err}", bin.display()))?;
    let started = Instant::now();
    loop {
        if health_ok(port) {
            return Ok(DaemonSession {
                port,
                child: Mutex::new(Some(child)),
            });
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err(format!("jarvisd on port {port} did not become ready"));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn default_port() -> u16 {
    std::env::var("JARVIS_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_PORT)
}

fn health_ok(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port)),
        Duration::from_millis(200),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let request =
        format!("GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    buf.contains("200") && buf.contains("\"status\":\"ok\"")
}
