//! Remotes, upstream tracking, status, push and pull.

use super::{Git, TimeoutKind};
use crate::error::{ErrorKind, LnkError, Result};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct StatusInfo {
    pub ahead: usize,
    pub behind: usize,
    pub remote: String,
    pub dirty: bool,
}

impl Git {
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

        self.run_git(TimeoutKind::Short, &["remote", "add", "--", name, url])?;
        Ok(())
    }

    /// `origin` when configured, otherwise the first remote.
    pub fn default_remote_name(&self) -> Result<Option<String>> {
        let output = self.run_git(TimeoutKind::Short, &["remote"])?;
        let text = output.stdout_text();
        let mut names = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let first = names.next();
        Ok(first
            .filter(|name| *name == "origin")
            .or_else(|| names.find(|name| *name == "origin"))
            .or(first)
            .map(ToOwned::to_owned))
    }

    pub fn remote_info(&self) -> Result<String> {
        let remote = self
            .default_remote_name()?
            .ok_or_else(LnkError::no_remote)?;
        self.remote_url(&remote)?
            .ok_or_else(|| LnkError::git("remote repository is not configured").with_path(remote))
    }

    pub fn status(&self) -> Result<StatusInfo> {
        let dirty = self.has_changes()?;
        let Some(remote) = self.default_remote_name()? else {
            return Ok(StatusInfo {
                ahead: self.local_commit_count(),
                behind: 0,
                remote: String::new(),
                dirty,
            });
        };

        if let Some(upstream) = self.upstream()? {
            return Ok(StatusInfo {
                ahead: self.ahead_count(&upstream),
                behind: self
                    .rev_list_count(&format!("HEAD..{upstream}"))
                    .unwrap_or(0),
                remote: upstream,
                dirty,
            });
        }

        // Without an upstream there is nothing to be behind of.
        let tracking = self
            .current_branch()?
            .map(|branch| format!("{remote}/{branch}"))
            .filter(|reference| self.rev_list_count(reference).is_some())
            .unwrap_or_else(|| format!("{remote}/main"));
        Ok(StatusInfo {
            ahead: self.ahead_count(&tracking),
            behind: 0,
            remote: tracking,
            dirty,
        })
    }

    pub fn push_remote(&self) -> Result<String> {
        self.required_remote("failed to push changes to remote repository")
    }

    pub fn push(&self, remote: &str) -> Result<()> {
        self.run_git(TimeoutKind::Long, &["push", "-u", remote, "HEAD"])?;
        Ok(())
    }

    pub fn pull(&self) -> Result<()> {
        let remote = self.required_remote("failed to pull changes from remote repository")?;
        if self.upstream()?.is_some() {
            self.run_git(TimeoutKind::Long, &["pull"])?;
        } else if let Some(branch) = self.current_branch()? {
            self.run_git(TimeoutKind::Long, &["pull", &remote, &branch])?;
        } else {
            self.run_git(TimeoutKind::Long, &["pull", &remote])?;
        }
        Ok(())
    }

    pub fn setup_upstream(&self) {
        // Best effort: `status`, `push` and `pull` all work without an upstream.
        for args in [
            &["branch", "--set-upstream-to=origin/main", "main"][..],
            &["branch", "--set-upstream-to=origin/master", "master"],
            &["branch", "--set-upstream-to=origin/HEAD"],
        ] {
            if self
                .run_git_raw(TimeoutKind::Short, args)
                .is_ok_and(|output| output.status.success())
            {
                return;
            }
        }
    }

    fn required_remote(&self, failure: &str) -> Result<String> {
        self.default_remote_name()?.ok_or_else(|| {
            let cause = LnkError::new(ErrorKind::NoRemote, "no remote repository is configured")
                .with_suggestion("add a remote repository first");
            LnkError::git(failure).with_suggestion(cause.to_string())
        })
    }

    fn remote_url(&self, name: &str) -> Result<Option<String>> {
        let output = self.run_git_raw(TimeoutKind::Short, &["remote", "get-url", "--", name])?;
        Ok(output
            .status
            .success()
            .then(|| output.stdout_text().trim().to_owned()))
    }

    fn current_branch(&self) -> Result<Option<String>> {
        let output = self.run_git_raw(
            TimeoutKind::Short,
            &["symbolic-ref", "--short", "-q", "HEAD"],
        )?;
        Ok(output
            .status
            .success()
            .then(|| output.stdout_text().trim().to_owned()))
    }

    fn upstream(&self) -> Result<Option<String>> {
        let output = self.run_git_raw(
            TimeoutKind::Short,
            &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        )?;
        Ok(output
            .status
            .success()
            .then(|| output.stdout_text().trim().to_owned()))
    }

    fn local_commit_count(&self) -> usize {
        self.rev_list_count("HEAD").unwrap_or(0)
    }

    fn ahead_count(&self, remote_branch: &str) -> usize {
        self.rev_list_count(&format!("{remote_branch}..HEAD"))
            .unwrap_or_else(|| self.local_commit_count())
    }

    fn rev_list_count(&self, range: &str) -> Option<usize> {
        let output = self
            .run_git_raw(TimeoutKind::Short, &["rev-list", "--count", range, "--"])
            .ok()?;
        if !output.status.success() {
            return None;
        }
        output.stdout_text().trim().parse().ok()
    }
}

fn validate_remote_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') {
        return Err(LnkError::git("invalid remote name")
            .with_suggestion("use a non-empty remote name that does not start with '-'"));
    }
    Ok(())
}
