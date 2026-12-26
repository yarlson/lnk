use std::{path::PathBuf, time::Duration};

use crate::{
    error::{LnkError, Result},
    fs::EntryKind,
    tracker,
};

pub use self::clone::CloneOutcome;
pub use self::command::GitTimeouts;
#[cfg(test)]
pub(crate) use self::command::REPOSITORY_OVERRIDES;
pub(crate) use self::command::clear_repository_overrides;
use self::command::{GitOutput, TimeoutKind};
pub use self::remote::StatusInfo;

mod clone;
mod command;
mod remote;

#[cfg(test)]
mod tests;

const SHORT_TIMEOUT: Duration = Duration::from_secs(30);
const LONG_TIMEOUT: Duration = Duration::from_secs(300);
/// File names are paths, never patterns: `a*` must not also match `ab`.
const LITERAL: &str = "--literal-pathspecs";

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Git {
    repo_path: PathBuf,
    timeouts: GitTimeouts,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DiffColor {
    Always,
    Never,
}

impl Git {
    pub fn new(repo_path: impl Into<PathBuf>) -> Self {
        Self::with_timeouts(
            repo_path,
            GitTimeouts {
                short: SHORT_TIMEOUT,
                long: LONG_TIMEOUT,
            },
        )
    }

    pub fn with_timeouts(repo_path: impl Into<PathBuf>, timeouts: GitTimeouts) -> Self {
        Self {
            repo_path: repo_path.into(),
            timeouts,
        }
    }

    pub fn init(&self) -> Result<()> {
        if self
            .run_git(TimeoutKind::Short, &["init", "-b", "main"])
            .is_ok()
        {
            return Ok(());
        }

        self.run_git(TimeoutKind::Short, &["init"])?;
        self.run_git(
            TimeoutKind::Short,
            &["symbolic-ref", "HEAD", "refs/heads/main"],
        )?;
        Ok(())
    }

    pub fn is_git_repository(&self) -> bool {
        self.repo_path.join(".git").exists()
    }

    /// An lnk index file marks the repository as lnk's, whatever its commits say.
    pub fn is_lnk_repository(&self) -> Result<bool> {
        if !self.is_git_repository() {
            return Ok(false);
        }
        // An index file next to a `.git` that git cannot read is not a repository.
        self.run_git(
            TimeoutKind::Short,
            &["rev-parse", "--resolve-git-dir", ".git"],
        )?;
        if tracker::has_index_file(&self.repo_path)? {
            return Ok(true);
        }
        Ok(self
            .commits()?
            .iter()
            .all(|commit| commit.starts_with("lnk:")))
    }

    pub fn commits(&self) -> Result<Vec<String>> {
        if !self.is_git_repository() {
            return Ok(Vec::new());
        }
        if !self.has_head()? {
            // Tell an unborn branch apart from a `.git` that git cannot read.
            self.run_git(
                TimeoutKind::Short,
                &["rev-parse", "--resolve-git-dir", ".git"],
            )?;
            return Ok(Vec::new());
        }

        let output = self.run_git(TimeoutKind::Short, &["log", "--format=%s"])?;
        Ok(output
            .stdout_text()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    pub fn add(&self, filename: &str) -> Result<()> {
        self.run_git(TimeoutKind::Short, &[LITERAL, "add", "--", filename])?;
        Ok(())
    }

    pub fn add_all(&self) -> Result<()> {
        self.run_git(TimeoutKind::Short, &["add", "-A"])?;
        Ok(())
    }

    /// Removes a path from the index only; the file on disk is left alone.
    pub fn remove(&self, filename: &str, kind: EntryKind) -> Result<()> {
        let mut args = vec![LITERAL, "rm", "--cached", "-f", "--ignore-unmatch"];
        if kind == EntryKind::Directory {
            args.push("-r");
        }
        args.extend(["--", filename]);
        self.run_git(TimeoutKind::Short, &args)?;
        Ok(())
    }

    /// Takes paths back out of the index after a failed operation.
    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        // `reset` needs a commit to reset to; before the first one, drop the entries.
        let command: &[&str] = if self.has_head()? {
            &["reset", "-q"]
        } else {
            &["rm", "--cached", "-r", "-f", "-q", "--ignore-unmatch"]
        };
        let mut args = vec![LITERAL];
        args.extend_from_slice(command);
        args.push("--");
        args.extend(paths.iter().map(String::as_str));
        self.run_git(TimeoutKind::Short, &args)?;
        Ok(())
    }

    pub fn has_staged_changes(&self, paths: &[String]) -> Result<bool> {
        let mut args = vec![LITERAL, "diff", "--cached", "--quiet", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.quiet_diff(&args)
    }

    pub fn commit(&self, message: &str) -> Result<()> {
        self.ensure_git_config()?;
        self.run_git(TimeoutKind::Short, &["commit", "-m", message])?;
        Ok(())
    }

    pub fn has_changes(&self) -> Result<bool> {
        let output = self.run_git(TimeoutKind::Short, &["status", "--porcelain"])?;
        Ok(!output.stdout.is_empty())
    }

    pub fn has_unresolved_conflicts(&self) -> Result<bool> {
        let unmerged = self.run_git(TimeoutKind::Short, &["ls-files", "-u"])?;
        if !unmerged.stdout.is_empty() {
            return Ok(true);
        }
        self.has_ref("MERGE_HEAD")
    }

    /// The name of a stopped operation other than a merge. A commit made now
    /// would land inside it, often on a detached `HEAD`.
    pub fn operation_in_progress(&self) -> Result<Option<&'static str>> {
        // Git keeps `REBASE_HEAD` after a finished rebase; only the state directories are exact.
        for state in ["rebase-merge", "rebase-apply"] {
            let output = self.run_git(TimeoutKind::Short, &["rev-parse", "--git-path", state])?;
            let path = self.repo_path.join(output.stdout_text().trim_end());
            let exists = path.try_exists().map_err(|err| {
                LnkError::filesystem(format!("unable to access Git state: {err}")).with_path(&path)
            })?;
            if exists {
                return Ok(Some("rebase"));
            }
        }
        for (reference, operation) in [
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
        ] {
            if self.has_ref(reference)? {
                return Ok(Some(operation));
            }
        }
        Ok(None)
    }

    /// The raw patch of tracked uncommitted changes (staged and unstaged);
    /// file contents need not be UTF-8.
    pub fn diff(&self, color: DiffColor) -> Result<Vec<u8>> {
        let color_flag = match color {
            DiffColor::Always => "--color=always",
            DiffColor::Never => "--color=never",
        };
        let args: &[&str] = if self.has_head()? {
            &["diff", "HEAD", color_flag]
        } else {
            &["diff", "--cached", color_flag]
        };
        Ok(self.run_git(TimeoutKind::Short, args)?.stdout)
    }

    pub fn has_diff(&self) -> Result<bool> {
        let args: &[&str] = if self.has_head()? {
            &["diff", "HEAD", "--quiet"]
        } else {
            &["diff", "--cached", "--quiet"]
        };
        self.quiet_diff(args)
    }

    fn quiet_diff(&self, args: &[&str]) -> Result<bool> {
        match self.run_git_raw(TimeoutKind::Short, args)?.status.code() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(LnkError::git("failed to get diff output")),
        }
    }

    fn has_head(&self) -> Result<bool> {
        self.has_ref("HEAD")
    }

    fn has_ref(&self, name: &str) -> Result<bool> {
        let output =
            self.run_git_raw(TimeoutKind::Short, &["rev-parse", "-q", "--verify", name])?;
        Ok(output.status.success())
    }

    fn ensure_git_config(&self) -> Result<()> {
        for (key, fallback) in [("user.name", "Lnk User"), ("user.email", "lnk@localhost")] {
            if self
                .run_git_raw(TimeoutKind::Short, &["config", key])?
                .stdout
                .is_empty()
            {
                self.run_git(TimeoutKind::Short, &["config", key, fallback])?;
            }
        }
        Ok(())
    }

    fn run_git(&self, kind: TimeoutKind, args: &[&str]) -> Result<GitOutput> {
        command::run_git(&self.repo_path, self.timeouts, kind, args)
    }

    fn run_git_raw(&self, kind: TimeoutKind, args: &[&str]) -> Result<GitOutput> {
        command::run_git_raw(&self.repo_path, self.timeouts, kind, args)
    }
}
