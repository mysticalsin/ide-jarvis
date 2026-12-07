//! Start `jarvisd` when nothing is already listening, or attach to the one that is.
//!
//! The desktop shell uses this so a second client does not launch a second daemon.
//! Attach waits on `GET /healthz` with `"ready":true`, not on the version endpoint.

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

/// Probe `127.0.0.1:port`. If `/healthz` is ready, attach. Otherwise spawn `bin`
/// unless a listener is already bound on `port`.
pub fn ensure_daemon(bin: &Path, port: u16) -> Result<DaemonSession, String> {
    if readiness_ok(port) {
        return Ok(session(port, None));
    }
    let mut child = if port_accepts(port) {
        None
    } else {
        Some(spawn_daemon(bin, port)?)
    };
    let started = Instant::now();
    loop {
        if readiness_ok(port) {
            return Ok(session(port, child));
        }
        if let Some(running) = child.as_mut() {
            if let Ok(Some(status)) = running.try_wait() {
                return Err(format!(
                    "jarvisd on port {port} exited ({status}) before it was ready"
                ));
            }
        }
        if started.elapsed() > Duration::from_secs(5) {
            if let Some(running) = child.as_mut() {
                let _ = running.kill();
                let _ = running.wait();
            }
            return Err(format!("jarvisd on port {port} did not become ready"));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn session(port: u16, child: Option<Child>) -> DaemonSession {
    DaemonSession {
        port,
        child: Mutex::new(child),
    }
}

fn spawn_daemon(bin: &Path, port: u16) -> Result<Child, String> {
    Command::new(bin)
        .args(["--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("cannot start {}: {err}", bin.display()))
}

pub fn default_port() -> u16 {
    std::env::var("JARVIS_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_PORT)
}

fn port_accepts(port: u16) -> bool {
    connect(port).is_ok()
}

fn readiness_ok(port: u16) -> bool {
    let Ok(mut stream) = connect(port) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let request =
        format!("GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    response_is_ready(&buf)
}

fn connect(port: u16) -> std::io::Result<TcpStream> {
    TcpStream::connect_timeout(
        &std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port)),
        Duration::from_millis(200),
    )
}

fn response_is_ready(raw: &str) -> bool {
    let Some(status_line) = raw.split('\n').next() else {
        return false;
    };
    let status_line = status_line.trim_end_matches('\r');
    let code_200 = status_line.split_whitespace().nth(1) == Some("200");
    code_200 && raw.contains("\"ready\":true")
}

#[cfg(test)]
mod tests {
    use super::response_is_ready;

    #[test]
    fn given_healthz_returns_200_ready_true_when_the_client_reads_it_then_the_daemon_is_ready() {
        let raw = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"ready\":true}";
        assert!(response_is_ready(raw));
    }

    #[test]
    fn given_healthz_returns_503_when_the_client_reads_it_then_the_daemon_is_not_ready() {
        let raw = "HTTP/1.1 503 Service Unavailable\r\n\r\n{\"status\":\"not_ready\",\"ready\":false,\"detail\":\"port 200 in use\"}";
        assert!(
            !response_is_ready(raw),
            "a 503 body that mentions 200 must not count as ready"
        );
    }
}
