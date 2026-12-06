//! Start `jarvisd` when nothing is already listening, or attach to the one that is.
//!
//! The desktop shell uses this so a second client does not launch a second daemon.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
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

/// Where the desktop shell should execute `jarvisd`.
///
/// An explicit override wins. Otherwise a `jarvisd` file beside the desktop
/// binary wins. The Debian layout keeps the shell in `/usr/lib/jarvis` and a
/// `/usr/bin/jarvis` entry point, so a binary under `bin/` also checks
/// `../lib/jarvis/jarvisd`.
pub fn resolve_daemon_bin(
    current_exe: Option<&Path>,
    env_override: Option<&std::ffi::OsStr>,
) -> PathBuf {
    if let Some(raw) = env_override {
        if !raw.is_empty() {
            return PathBuf::from(raw);
        }
    }
    if let Some(exe) = current_exe {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("jarvisd");
            if sibling.is_file() {
                return sibling;
            }
            let packaged = dir.join("../lib/jarvis/jarvisd");
            if packaged.is_file() {
                return packaged;
            }
        }
    }
    PathBuf::from("jarvisd")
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

#[cfg(test)]
mod tests {
    use super::resolve_daemon_bin;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jarvis-resolve-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("scratch");
        dir
    }

    #[test]
    fn resolve_daemon_bin_prefers_jarvisd_bin_override() {
        let dir = scratch("override");
        let override_bin = dir.join("custom-daemon");
        fs::write(&override_bin, b"daemon").unwrap();
        let resolved = resolve_daemon_bin(
            Some(&dir.join("jarvis-desktop")),
            Some(override_bin.as_os_str()),
        );
        assert_eq!(resolved, override_bin);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn resolve_daemon_bin_ignores_an_empty_override() {
        let resolved = resolve_daemon_bin(None, Some(std::ffi::OsStr::new("")));
        assert_eq!(resolved, PathBuf::from("jarvisd"));
    }

    #[test]
    fn resolve_daemon_bin_uses_sibling_jarvisd_beside_the_desktop_binary() {
        let dir = scratch("sibling");
        let exe = dir.join("jarvis-desktop");
        let daemon = dir.join("jarvisd");
        fs::write(&exe, b"desktop").unwrap();
        fs::write(&daemon, b"daemon").unwrap();
        let resolved = resolve_daemon_bin(Some(&exe), None);
        assert_eq!(resolved, daemon);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn resolve_daemon_bin_uses_lib_jarvis_when_the_entry_point_is_under_usr_bin() {
        let root = scratch("usrbin");
        let bin_dir = root.join("usr/bin");
        let lib_dir = root.join("usr/lib/jarvis");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&lib_dir).unwrap();
        let exe = bin_dir.join("jarvis");
        fs::write(&exe, b"desktop").unwrap();
        let daemon = lib_dir.join("jarvisd");
        fs::write(&daemon, b"daemon").unwrap();
        let resolved = resolve_daemon_bin(Some(&exe), None);
        assert_eq!(
            fs::canonicalize(&resolved).unwrap(),
            fs::canonicalize(&daemon).unwrap()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn resolve_daemon_bin_returns_the_name_jarvisd_when_nothing_is_installed() {
        let resolved = resolve_daemon_bin(Some(Path::new("/no/such/jarvis-desktop")), None);
        assert_eq!(resolved, PathBuf::from("jarvisd"));
    }
}
