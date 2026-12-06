//! Git invocations for the worktree provider.
//!
//! Every call is `std::process::Command`. No git library is linked.

use crate::WorkspaceError;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    args: Vec<String>,
}

pub(crate) fn run(repo: Option<&Path>, args: &[&str]) -> Result<Output, WorkspaceError> {
    let mut full: Vec<String> = Vec::new();
    if let Some(repo) = repo {
        full.push("-C".to_string());
        full.push(utf8_path(repo)?);
    }
    full.extend(args.iter().map(|arg| (*arg).to_string()));

    let mut cmd = Command::new("git");
    // A parent process may have pointed git at a different checkout.
    cmd.env_remove("GIT_DIR");
    cmd.env_remove("GIT_WORK_TREE");
    cmd.env_remove("GIT_INDEX_FILE");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.stdin(Stdio::null());
    cmd.args(&full);

    let output = cmd
        .output()
        .map_err(|source| WorkspaceError::io(Path::new("git"), source))?;
    Ok(Output {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        args: full,
    })
}

pub(crate) fn stdout(repo: &Path, args: &[&str]) -> Result<String, WorkspaceError> {
    let out = run(Some(repo), args)?;
    if out.code == Some(0) {
        Ok(out.stdout)
    } else {
        Err(failure(out))
    }
}

/// Exit 0 is `true`, exit 1 is `false`. Anything else is a git failure.
pub(crate) fn exited_zero(repo: Option<&Path>, args: &[&str]) -> Result<bool, WorkspaceError> {
    let out = run(repo, args)?;
    match out.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failure(out)),
    }
}

pub(crate) fn utf8_path(path: &Path) -> Result<String, WorkspaceError> {
    path.to_str().map(str::to_string).ok_or_else(|| {
        WorkspaceError::invalid(format!("path is not valid UTF-8: {}", path.display()))
    })
}

fn failure(out: Output) -> WorkspaceError {
    let detail = if out.stderr.is_empty() {
        match out.code {
            Some(code) => format!("exit {code}"),
            None => "terminated by signal".to_string(),
        }
    } else {
        out.stderr
    };
    WorkspaceError::Git {
        args: out.args.join(" "),
        stderr: detail,
    }
}
