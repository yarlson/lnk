use std::{
    io::Read,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::error::{LnkError, Result};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum TimeoutKind {
    Short,
    Long,
}

#[derive(Debug, Clone)]
pub struct GitOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl GitOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct GitTimeouts {
    pub short: Duration,
    pub long: Duration,
}

impl GitTimeouts {
    pub fn for_kind(self, kind: TimeoutKind) -> Duration {
        match kind {
            TimeoutKind::Short => self.short,
            TimeoutKind::Long => self.long,
        }
    }
}

pub fn run_git(
    working_dir: &Path,
    timeouts: GitTimeouts,
    kind: TimeoutKind,
    args: &[&str],
) -> Result<GitOutput> {
    let output = run_git_raw(working_dir, timeouts, kind, args)?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(git_command_error(&output))
    }
}

pub fn run_git_raw(
    working_dir: &Path,
    timeouts: GitTimeouts,
    kind: TimeoutKind,
    args: &[&str],
) -> Result<GitOutput> {
    let timeout = timeouts.for_kind(kind);
    if timeout.is_zero() {
        return Err(LnkError::git_timeout());
    }

    let mut child = Command::new("git")
        .args(args)
        .current_dir(working_dir)
        // Messages are matched and shown in one language, and git never waits for input.
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| LnkError::git(format!("failed to start git: {err}")))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| LnkError::git("failed to capture git stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| LnkError::git("failed to capture git stderr"))?;
    let stdout_reader = thread::spawn(move || read_pipe(stdout));
    let stderr_reader = thread::spawn(move || read_pipe(stderr));
    let started = Instant::now();

    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|err| LnkError::git(format!("failed to wait for git: {err}")))?
        {
            return Ok(GitOutput {
                status,
                stdout: join_pipe(stdout_reader)?,
                stderr: join_pipe(stderr_reader)?,
            });
        }

        if started.elapsed() >= timeout {
            // Both can only fail if git has already exited. The readers stay
            // detached: a grandchild can hold the pipes open long after git dies.
            let _ = child.kill();
            let _ = child.wait();
            return Err(LnkError::git_timeout());
        }

        thread::sleep(Duration::from_millis(10));
    }
}

fn read_pipe(mut pipe: impl Read) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn join_pipe(handle: thread::JoinHandle<std::io::Result<Vec<u8>>>) -> Result<Vec<u8>> {
    handle
        .join()
        .map_err(|_| LnkError::git("failed to join git output reader"))?
        .map_err(|err| LnkError::git(format!("failed to read git output: {err}")))
}

/// Git reports merge conflicts and "nothing to commit" on stdout, not stderr.
fn git_command_error(output: &GitOutput) -> LnkError {
    let stderr = output.stderr_text();
    let stdout = output.stdout_text();
    let mut detail = vec![stderr.trim()];
    if detail[0].is_empty()
        || ["CONFLICT", "error:", "nothing to commit"]
            .iter()
            .any(|marker| stdout.contains(marker))
    {
        detail.push(stdout.trim());
    }
    detail.retain(|part| !part.is_empty());

    if detail.is_empty() {
        LnkError::git("git operation failed")
    } else {
        LnkError::git("git operation failed").with_suggestion(detail.join("\n"))
    }
}
