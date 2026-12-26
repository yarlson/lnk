use std::{
    io::{ErrorKind, IsTerminal, Read},
    path::Path,
    process::{Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use crate::error::{LnkError, Result};

/// Set by Git for hooks or repo overrides, and able to point commands at another repository.
pub(crate) const REPOSITORY_OVERRIDES: [&str; 14] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_SHALLOW_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_CONFIG",
];

pub(crate) fn clear_repository_overrides(command: &mut Command) {
    for name in REPOSITORY_OVERRIDES {
        command.env_remove(name);
    }
}
/// Time to collect output that git wrote just before it exited at the deadline.
const MIN_DRAIN: Duration = Duration::from_millis(500);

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

    let mut command = Command::new("git");
    clear_repository_overrides(&mut command);
    set_terminal_prompt(&mut command, std::io::stdin().is_terminal());
    let mut child = command
        .args(args)
        .current_dir(working_dir)
        // Messages are matched and shown in one language.
        .env("LC_ALL", "C")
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
    let stdout = read_in_background(stdout);
    let stderr = read_in_background(stderr);
    let deadline = Instant::now() + timeout;

    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|err| LnkError::git(format!("failed to wait for git: {err}")))?
        {
            let deadline = deadline.max(Instant::now() + MIN_DRAIN);
            return Ok(GitOutput {
                status,
                stdout: collect_output(&stdout, deadline)?,
                stderr: collect_output(&stderr, deadline)?,
            });
        }

        if Instant::now() >= deadline {
            // Both can only fail if git has already exited. The readers stay
            // detached: a grandchild can hold the pipes open long after git dies.
            let _ = child.kill();
            let _ = child.wait();
            return Err(LnkError::git_timeout());
        }

        thread::sleep(Duration::from_millis(10));
    }
}

/// Git prompts on `/dev/tty`, so a null stdin alone does not stop it. Without a
/// terminal on lnk's own stdin, nobody is expected to answer.
pub(super) fn set_terminal_prompt(command: &mut Command, stdin_is_terminal: bool) {
    if !stdin_is_terminal {
        command.env("GIT_TERMINAL_PROMPT", "0");
    }
}

fn read_in_background(mut pipe: impl Read + Send + 'static) -> Receiver<std::io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            let chunk = match pipe.read(&mut buffer) {
                Ok(0) => return,
                Ok(count) => Ok(buffer[..count].to_vec()),
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => Err(err),
            };
            let failed = chunk.is_err();
            if sender.send(chunk).is_err() || failed {
                return;
            }
        }
    });
    receiver
}

/// Collects output until the pipe closes. A process that a hook left running can
/// hold it open; at the deadline, git's own result still counts, because an
/// error here would undo files for a commit that exists.
fn collect_output(
    chunks: &Receiver<std::io::Result<Vec<u8>>>,
    deadline: Instant,
) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(chunk) = chunks.recv_timeout(remaining) else {
            return Ok(output);
        };
        output.extend(
            chunk.map_err(|err| LnkError::git(format!("failed to read git output: {err}")))?,
        );
        if remaining.is_zero() {
            return Ok(output);
        }
    }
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
