//! Read a process tree from a proc filesystem.
//!
//! `proc_root` is `/proc` on the host and a fixture directory in tests. The
//! root process must already be inside the card workspace. CPU ticks are
//! `utime + stime` from `stat`. RSS bytes are `VmRSS` kilobytes times 1024.
//! Listening ports are TCP sockets in state `0A` whose inode is open in the
//! tree. Nothing here is estimated.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ControlError;

#[derive(Debug, Clone)]
pub struct InspectRequest {
    pub session_id: String,
    pub pid: u32,
    pub workspace_root: PathBuf,
    pub proc_root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessNode {
    pub pid: u32,
    pub ppid: u32,
    pub command: String,
    pub children: Vec<ProcessNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub session_id: String,
    pub pid: u32,
    pub ppid: u32,
    pub cwd: String,
    pub command: String,
    pub exited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub listening_ports: Vec<u16>,
    pub cpu_ticks: u64,
    pub rss_bytes: u64,
    pub tree: ProcessNode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Inspected {
    pub process: ProcessSnapshot,
    pub conflicts: Vec<crate::PortConflict>,
}

pub(crate) fn read_snapshot(request: &InspectRequest) -> Result<ProcessSnapshot, ControlError> {
    if request.pid == 0 {
        return Err(ControlError::invalid("pid 0 is not a session process"));
    }
    let dir = request.proc_root.join(request.pid.to_string());
    if !dir.is_dir() {
        return Err(ControlError::not_found(format!(
            "pid {} not found",
            request.pid
        )));
    }
    let workspace = fs::canonicalize(&request.workspace_root)
        .map_err(|err| ControlError::invalid(format!("workspace_root does not exist: {err}")))?;
    if workspace == Path::new("/") {
        return Err(ControlError::HostShellForbidden);
    }
    let cwd_link = read_link(&dir.join("cwd"))?;
    let cwd = fs::canonicalize(&cwd_link).map_err(|_| ControlError::HostShellForbidden)?;
    if !cwd.starts_with(&workspace) {
        return Err(ControlError::HostShellForbidden);
    }

    let status = read_to_string(&dir.join("status"))?;
    let ppid = parse_ppid(&status)?;
    let cpu_ticks = cpu_ticks(&read_to_string(&dir.join("stat"))?)?;
    let rss_bytes = parse_rss(&status)?;
    let mut visited = BTreeSet::new();
    let tree = read_node(&request.proc_root, request.pid, ppid, &mut visited)?;
    let listening_ports = listening_ports_tree(&request.proc_root, &tree)?;
    Ok(ProcessSnapshot {
        session_id: request.session_id.clone(),
        pid: request.pid,
        ppid,
        cwd: cwd.display().to_string(),
        command: tree.command.clone(),
        exited: false,
        exit_code: None,
        listening_ports,
        cpu_ticks,
        rss_bytes,
        tree,
    })
}

fn read_node(
    proc_root: &Path,
    pid: u32,
    ppid: u32,
    visited: &mut BTreeSet<u32>,
) -> Result<ProcessNode, ControlError> {
    visited.insert(pid);
    let dir = proc_root.join(pid.to_string());
    let status = read_to_string(&dir.join("status"))?;
    let command = read_command(&dir, &status)?;
    let mut children = Vec::new();
    for child in child_pids(proc_root, pid)? {
        if visited.contains(&child) {
            continue;
        }
        let child_dir = proc_root.join(child.to_string());
        let child_status = read_to_string(&child_dir.join("status"))?;
        let child_ppid = parse_ppid(&child_status)?;
        children.push(read_node(proc_root, child, child_ppid, visited)?);
    }
    Ok(ProcessNode {
        pid,
        ppid,
        command,
        children,
    })
}

fn child_pids(proc_root: &Path, parent: u32) -> Result<Vec<u32>, ControlError> {
    let mut kids = Vec::new();
    let entries = fs::read_dir(proc_root).map_err(|err| ControlError::io(proc_root, err))?;
    for entry in entries {
        let entry = entry.map_err(|err| ControlError::io(proc_root, err))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let status_path = entry.path().join("status");
        let status = match fs::read_to_string(&status_path) {
            Ok(status) => status,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                ) || err.raw_os_error() == Some(3) =>
            {
                continue;
            }
            Err(err) => return Err(ControlError::io(&status_path, err)),
        };
        if status_field(&status, "PPid").and_then(|value| value.parse::<u32>().ok()) == Some(parent)
        {
            kids.push(pid);
        }
    }
    kids.sort_unstable();
    Ok(kids)
}

fn listening_ports_tree(proc_root: &Path, node: &ProcessNode) -> Result<Vec<u16>, ControlError> {
    let mut ports = listening_ports(proc_root, node.pid)?;
    for child in &node.children {
        ports.extend(listening_ports_tree(proc_root, child)?);
    }
    ports.sort_unstable();
    ports.dedup();
    Ok(ports)
}

fn listening_ports(proc_root: &Path, pid: u32) -> Result<Vec<u16>, ControlError> {
    let inodes = socket_inodes(proc_root, pid)?;
    if inodes.is_empty() {
        return Ok(Vec::new());
    }
    let mut ports = Vec::new();
    for name in ["net/tcp", "net/tcp6"] {
        let path = proc_root.join(name);
        if !path.is_file() {
            continue;
        }
        let text = read_to_string(&path)?;
        ports.extend(listen_ports(&text, &inodes));
    }
    ports.sort_unstable();
    ports.dedup();
    Ok(ports)
}

fn socket_inodes(proc_root: &Path, pid: u32) -> Result<BTreeSet<u64>, ControlError> {
    let fd_dir = proc_root.join(pid.to_string()).join("fd");
    let mut inodes = BTreeSet::new();
    let entries = match fs::read_dir(&fd_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(inodes),
        Err(err) => return Err(ControlError::io(&fd_dir, err)),
    };
    for entry in entries {
        let entry = entry.map_err(|err| ControlError::io(&fd_dir, err))?;
        let Ok(target) = fs::read_link(entry.path()) else {
            continue;
        };
        if let Some(inode) = socket_inode(target.as_os_str()) {
            inodes.insert(inode);
        }
    }
    Ok(inodes)
}

fn socket_inode(target: &std::ffi::OsStr) -> Option<u64> {
    let text = target.to_str()?;
    let rest = text.strip_prefix("socket:[")?.strip_suffix(']')?;
    rest.parse().ok()
}

fn listen_ports(text: &str, inodes: &BTreeSet<u64>) -> Vec<u16> {
    let mut ports = Vec::new();
    for line in text.lines() {
        if line.contains("local_address") {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || !fields[3].eq_ignore_ascii_case("0A") {
            continue;
        }
        let Ok(inode) = fields[9].parse::<u64>() else {
            continue;
        };
        if !inodes.contains(&inode) {
            continue;
        }
        let Some(port_hex) = fields[1].rsplit(':').next() else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(port_hex, 16) else {
            continue;
        };
        if port != 0 {
            ports.push(port);
        }
    }
    ports
}

fn read_command(dir: &Path, status: &str) -> Result<String, ControlError> {
    let fallback = status_field(status, "Name").unwrap_or_else(|| "?".to_owned());
    let path = dir.join("cmdline");
    let bytes = fs::read(&path).map_err(|err| ControlError::io(&path, err))?;
    Ok(command_from(&bytes, &fallback))
}

fn command_from(bytes: &[u8], fallback: &str) -> String {
    let parts: Vec<String> = bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    if parts.is_empty() {
        fallback.to_owned()
    } else {
        parts.join(" ")
    }
}

fn read_link(path: &Path) -> Result<PathBuf, ControlError> {
    fs::read_link(path).map_err(|err| ControlError::io(path, err))
}

fn read_to_string(path: &Path) -> Result<String, ControlError> {
    fs::read_to_string(path).map_err(|err| ControlError::io(path, err))
}

fn status_field(status: &str, key: &str) -> Option<String> {
    status.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key).then(|| value.trim().to_owned())
    })
}

fn parse_ppid(status: &str) -> Result<u32, ControlError> {
    let value = status_field(status, "PPid")
        .ok_or_else(|| ControlError::invalid("process status has no PPid"))?;
    value
        .parse()
        .map_err(|_| ControlError::invalid("PPid is not a number"))
}

fn parse_rss(status: &str) -> Result<u64, ControlError> {
    let Some(value) = status_field(status, "VmRSS") else {
        return Ok(0);
    };
    let kb = value
        .split_whitespace()
        .next()
        .unwrap_or("0")
        .parse::<u64>()
        .map_err(|_| ControlError::invalid("VmRSS is not a number"))?;
    Ok(kb.saturating_mul(1024))
}

fn cpu_ticks(stat: &str) -> Result<u64, ControlError> {
    let Some(end) = stat.rfind(')') else {
        return Err(ControlError::invalid("proc stat has no comm field"));
    };
    let rest: Vec<&str> = stat[end + 1..].split_whitespace().collect();
    if rest.len() < 13 {
        return Err(ControlError::invalid("proc stat is missing cpu fields"));
    }
    let utime: u64 = rest[11]
        .parse()
        .map_err(|_| ControlError::invalid("utime is not a number"))?;
    let stime: u64 = rest[12]
        .parse()
        .map_err(|_| ControlError::invalid("stime is not a number"))?;
    Ok(utime.saturating_add(stime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_ticks_sum_utime_and_stime_after_the_comm_field() {
        assert_eq!(
            cpu_ticks("10 (sleep) S 1 0 0 0 0 0 0 0 0 0 10 5").unwrap(),
            15
        );
        assert_eq!(
            cpu_ticks("10 (my sleep) S 1 0 0 0 0 0 0 0 0 0 4 6").unwrap(),
            10
        );
    }

    #[test]
    fn parses_a_listening_socket_and_ignores_established() {
        let text = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:170D 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 6882 1 00000000209ed195 100 0 0 10 0
   1: 0100007F:170D 00000000:0000 01 00000000:00000000 00:00000000 00000000  1000        0 6882 1 00000000209ed195 100 0 0 10 0
";
        let mut inodes = BTreeSet::new();
        inodes.insert(6882);
        assert_eq!(listen_ports(text, &inodes), vec![0x170D]);
    }
}
