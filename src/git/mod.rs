use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::error::{LnkError, Result};

pub use self::command::GitTimeouts;
use self::command::{GitOutput, TimeoutKind};

mod command;

const SHORT_TIMEOUT: Duration = Duration::from_secs(30);
const LONG_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Git {
    repo_path: PathBuf,
    timeouts: GitTimeouts,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct StatusInfo {
    pub ahead: usize,
    pub behind: usize,
    pub remote: String,
    pub dirty: bool,
}

impl Git {
    pub fn new(repo_path: impl Into<PathBuf>) -> Self {
        Self {
            repo_path: repo_path.into(),
            timeouts: GitTimeouts {
                short: SHORT_TIMEOUT,
                long: LONG_TIMEOUT,
            },
        }
    }

    pub fn with_timeouts(repo_path: impl Into<PathBuf>, timeouts: GitTimeouts) -> Self {
        Self {
            repo_path: repo_path.into(),
            timeouts,
        }
    }

    pub fn init(&self) -> Result<()> {
        if self
            .run_git(TimeoutKind::Short, ["init", "-b", "main"])
            .is_ok()
        {
            return Ok(());
        }

        self.run_git(TimeoutKind::Short, ["init"])?;
        self.run_git(
            TimeoutKind::Short,
            ["symbolic-ref", "HEAD", "refs/heads/main"],
        )?;
        Ok(())
    }

    pub fn is_git_repository(&self) -> bool {
        self.repo_path.join(".git").exists()
    }

    pub fn is_lnk_repository(&self) -> bool {
        if !self.is_git_repository() {
            return false;
        }

        let Ok(commits) = self.commits() else {
            return false;
        };

        commits.is_empty() || commits.iter().all(|commit| commit.starts_with("lnk:"))
    }

    pub fn commits(&self) -> Result<Vec<String>> {
        if !self.is_git_repository() {
            return Ok(Vec::new());
        }

        let output = self.run_git_raw(TimeoutKind::Short, ["log", "--oneline", "--format=%s"])?;
        if !output.status.success() {
            let text = format!("{}{}", output.stdout, output.stderr);
            if text.contains("does not have any commits yet") {
                return Ok(Vec::new());
            }
            return Err(LnkError::git("git operation failed"));
        }

        Ok(output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    pub fn add_remote(&self, name: &str, url: &str) -> Result<()> {
        validate_remote_name(name)?;
        if let Some(existing) = self.remote_url(name)? {
            if existing == url {
                return Ok(());
            }
            return Err(
                LnkError::git("remote is already configured with a different repository")
                    .with_path(name)
                    .with_suggestion(format!("existing: {existing}, new: {url}")),
            );
        }

        self.run_git(TimeoutKind::Short, ["remote", "add", name, url])?;
        Ok(())
    }

    pub fn remote_info(&self) -> Result<String> {
        if let Some(url) = self.remote_url("origin")? {
            return Ok(url);
        }

        let output = self.run_git(TimeoutKind::Short, ["remote"])?;
        let remote = output
            .stdout
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .ok_or_else(LnkError::no_remote)?;

        self.remote_url(remote)?
            .ok_or_else(|| LnkError::git("remote repository is not configured").with_path(remote))
    }

    pub fn status(&self) -> Result<StatusInfo> {
        let dirty = self.has_changes()?;
        match self.remote_info() {
            Ok(_) => {}
            Err(err) if err.kind() == &crate::error::ErrorKind::NoRemote => {
                return Ok(StatusInfo {
                    ahead: self.local_commit_count(),
                    behind: 0,
                    remote: String::new(),
                    dirty,
                });
            }
            Err(err) => return Err(err),
        }

        let upstream = match self.run_git_raw(
            TimeoutKind::Short,
            ["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        )? {
            output if output.status.success() => output.stdout.trim().to_owned(),
            _ => "origin/main".to_owned(),
        };

        Ok(StatusInfo {
            ahead: self.ahead_count(&upstream),
            behind: self.behind_count(&upstream),
            remote: upstream,
            dirty,
        })
    }

    pub fn has_changes(&self) -> Result<bool> {
        let output = self.run_git(TimeoutKind::Short, ["status", "--porcelain"])?;
        Ok(!output.stdout.trim().is_empty())
    }

    pub fn diff(&self, color: bool) -> Result<String> {
        let color_flag = if color {
            "--color=always"
        } else {
            "--color=never"
        };
        Ok(self
            .run_git(TimeoutKind::Short, ["diff", color_flag])?
            .stdout)
    }

    pub fn has_diff(&self) -> Result<bool> {
        let output = self.run_git_raw(TimeoutKind::Short, ["diff", "--quiet"])?;
        if output.status.success() {
            return Ok(false);
        }
        match output.status.code() {
            Some(1) => Ok(true),
            _ => Err(LnkError::git("failed to get diff output")),
        }
    }

    pub fn add(&self, filename: &str) -> Result<()> {
        self.run_git(TimeoutKind::Short, ["add", "--", filename])?;
        Ok(())
    }

    pub fn add_all(&self) -> Result<()> {
        self.run_git(TimeoutKind::Short, ["add", "-A"])?;
        Ok(())
    }

    pub fn remove(&self, filename: &str) -> Result<()> {
        let full_path = self.repo_path.join(filename);
        if fs::metadata(full_path)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false)
        {
            self.run_git(TimeoutKind::Short, ["rm", "-r", "--cached", "--", filename])?;
        } else {
            self.run_git(TimeoutKind::Short, ["rm", "--cached", "--", filename])?;
        }
        Ok(())
    }

    pub fn commit(&self, message: &str) -> Result<()> {
        self.ensure_git_config()?;
        self.run_git(TimeoutKind::Short, ["commit", "-m", message])?;
        Ok(())
    }

    pub fn push(&self) -> Result<()> {
        self.remote_info().map_err(|err| {
            LnkError::git("failed to push changes to remote repository")
                .with_suggestion(err.to_string())
        })?;
        self.run_git(TimeoutKind::Long, ["push", "-u", "origin", "HEAD"])?;
        Ok(())
    }

    pub fn pull(&self) -> Result<()> {
        self.remote_info().map_err(|err| {
            LnkError::git("failed to pull changes from remote repository")
                .with_suggestion(err.to_string())
        })?;
        self.run_git(TimeoutKind::Long, ["pull", "origin"])?;
        Ok(())
    }

    pub fn clone_repo(&self, url: &str) -> Result<()> {
        remove_existing_path(&self.repo_path)?;
        let parent = self
            .repo_path
            .parent()
            .ok_or_else(|| LnkError::git("clone path has no parent").with_path(&self.repo_path))?;
        fs::create_dir_all(parent).map_err(|err| {
            LnkError::filesystem(format!("failed to create directory: {err}")).with_path(parent)
        })?;

        command::run_git(
            parent,
            self.timeouts,
            TimeoutKind::Long,
            [
                "clone",
                "--",
                url,
                self.repo_path.to_string_lossy().as_ref(),
            ],
        )?;
        self.setup_upstream();
        Ok(())
    }

    pub fn setup_upstream(&self) {
        if self
            .run_git_raw(
                TimeoutKind::Short,
                ["branch", "--set-upstream-to=origin/main", "main"],
            )
            .map(|output| output.status.success())
            .unwrap_or(false)
        {
            return;
        }
        if self
            .run_git_raw(
                TimeoutKind::Short,
                ["branch", "--set-upstream-to=origin/master", "master"],
            )
            .map(|output| output.status.success())
            .unwrap_or(false)
        {
            return;
        }
        let _ = self.run_git_raw(
            TimeoutKind::Short,
            ["branch", "--set-upstream-to=origin/HEAD"],
        );
    }

    fn remote_url(&self, name: &str) -> Result<Option<String>> {
        let output = self.run_git_raw(TimeoutKind::Short, ["remote", "get-url", name])?;
        if !output.status.success() {
            return Ok(None);
        }

        Ok(Some(output.stdout.trim().to_owned()))
    }

    fn ensure_git_config(&self) -> Result<()> {
        if self
            .run_git_raw(TimeoutKind::Short, ["config", "user.name"])?
            .stdout
            .trim()
            .is_empty()
        {
            self.run_git(TimeoutKind::Short, ["config", "user.name", "Lnk User"])?;
        }

        if self
            .run_git_raw(TimeoutKind::Short, ["config", "user.email"])?
            .stdout
            .trim()
            .is_empty()
        {
            self.run_git(
                TimeoutKind::Short,
                ["config", "user.email", "lnk@localhost"],
            )?;
        }

        Ok(())
    }

    fn local_commit_count(&self) -> usize {
        self.rev_list_count("HEAD").unwrap_or(0)
    }

    fn ahead_count(&self, remote_branch: &str) -> usize {
        let range = format!("{remote_branch}..HEAD");
        self.rev_list_count(&range)
            .unwrap_or_else(|| self.local_commit_count())
    }

    fn behind_count(&self, remote_branch: &str) -> usize {
        let range = format!("HEAD..{remote_branch}");
        self.rev_list_count(&range).unwrap_or(0)
    }

    fn rev_list_count(&self, range: &str) -> Option<usize> {
        let Ok(output) = self.run_git_raw(TimeoutKind::Short, ["rev-list", "--count", range])
        else {
            return None;
        };
        if !output.status.success() {
            return None;
        }
        output.stdout.trim().parse().ok()
    }

    fn run_git<const N: usize>(&self, kind: TimeoutKind, args: [&str; N]) -> Result<GitOutput> {
        command::run_git(&self.repo_path, self.timeouts, kind, args)
    }

    fn run_git_raw<const N: usize>(&self, kind: TimeoutKind, args: [&str; N]) -> Result<GitOutput> {
        command::run_git_raw(&self.repo_path, self.timeouts, kind, args)
    }
}

fn remove_existing_path(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path).map_err(|err| {
            LnkError::filesystem(format!("failed to prepare directory: {err}")).with_path(path)
        }),
        Ok(_) => fs::remove_file(path).map_err(|err| {
            LnkError::filesystem(format!("failed to prepare directory: {err}")).with_path(path)
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => {
            Err(LnkError::filesystem(format!("failed to prepare directory: {err}")).with_path(path))
        }
    }
}

fn validate_remote_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') {
        return Err(LnkError::git("invalid remote name")
            .with_suggestion("use a non-empty remote name that does not start with '-'"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
