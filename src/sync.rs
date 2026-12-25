use std::{fs, path::Path};

use crate::{
    error::{LnkError, Result},
    fs::{
        FileSystem, SymlinkSnapshot, SymlinkStatus, is_safe_link_path, storage_path_for_relative,
    },
    git::{DiffColor, Git, StatusInfo},
    paths::{HostScope, RepoPath, home_dir},
    rollback::Rollback,
    tracker::Tracker,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct SyncService {
    git: Git,
    tracker: Tracker,
}

#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct RestoreInfo {
    pub restored: Vec<String>,
    pub backed_up: Vec<String>,
    /// Tracked, but absent from storage.
    pub missing: Vec<String>,
    /// Restoring these could have damaged the lnk repository, or reached
    /// outside storage or the home directory.
    pub refused: Vec<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct PushInfo {
    pub committed: bool,
}

impl SyncService {
    pub fn new(repo_path: RepoPath, host_scope: HostScope) -> Self {
        Self {
            git: Git::new(repo_path.as_path()),
            tracker: Tracker::new(repo_path, host_scope),
        }
    }

    pub fn status(&self) -> Result<StatusInfo> {
        self.ensure_initialized()?;
        self.git.status()
    }

    pub fn diff(&self, color: DiffColor) -> Result<Vec<u8>> {
        self.ensure_initialized()?;
        self.git.diff(color)
    }

    pub fn has_diff(&self) -> Result<bool> {
        self.ensure_initialized()?;
        self.git.has_diff()
    }

    pub fn push(&self, message: &str) -> Result<PushInfo> {
        self.ensure_initialized()?;
        if let Some(operation) = self.git.operation_in_progress()? {
            return Err(LnkError::git(format!("a {operation} is in progress"))
                .with_path(self.tracker.repo_path())
                .with_suggestion("finish or abort it there, then push again"));
        }
        // `add -A` would record conflict markers as the resolution.
        if self.git.has_unresolved_conflicts()? {
            return Err(LnkError::git("repository has unresolved merge conflicts")
                .with_path(self.tracker.repo_path())
                .with_suggestion("resolve them and run 'git commit' there, then push again"));
        }
        // Without a remote there is nothing to push, so make no commit either.
        let remote = self.git.push_remote()?;
        let committed = self.git.has_changes()?;
        if committed {
            self.git.add_all()?;
            self.git.commit(message)?;
        }
        self.git.push(&remote)?;
        Ok(PushInfo { committed })
    }

    pub fn pull(&self) -> Result<RestoreInfo> {
        self.ensure_initialized()?;
        self.git.pull()?;
        self.restore_symlinks()
    }

    pub fn list(&self) -> Result<Vec<String>> {
        self.ensure_initialized()?;
        self.tracker.managed_items()
    }

    pub fn restore_symlinks(&self) -> Result<RestoreInfo> {
        self.restore_items(self.tracker.managed_items()?)
    }

    pub(crate) fn restore_symlinks_for_items(&self, items: Vec<String>) -> Result<RestoreInfo> {
        self.restore_items(items)
    }

    fn restore_items(&self, items: Vec<String>) -> Result<RestoreInfo> {
        let mut info = RestoreInfo::default();
        let home = home_dir()?;

        for relative_path in items {
            let Ok(repo_item) = self.tracker.confined_storage_path(&relative_path) else {
                info.refused.push(relative_path);
                continue;
            };
            if !stored_item_exists(&repo_item)? {
                info.missing.push(relative_path);
                continue;
            }

            let link_path = storage_path_for_relative(&home, &relative_path)?;
            let status = FileSystem::symlink_status(&link_path, &repo_item)?;
            if status == SymlinkStatus::Valid {
                continue;
            }
            if !is_safe_link_path(&link_path, &home, self.tracker.repo_path()) {
                info.refused.push(relative_path);
                continue;
            }
            replace_with_link(&repo_item, &link_path, &status)?;
            if status == SymlinkStatus::NotSymlink {
                info.backed_up.push(relative_path.clone());
            }
            info.restored.push(relative_path);
        }

        Ok(info)
    }

    pub(crate) fn ensure_initialized(&self) -> Result<()> {
        if self.git.is_git_repository() {
            Ok(())
        } else {
            Err(LnkError::not_initialized())
        }
    }
}

/// Puts a link to `repo_item` at `link_path`, or leaves what was there in place.
fn replace_with_link(repo_item: &Path, link_path: &Path, status: &SymlinkStatus) -> Result<()> {
    let mut backup = None;
    let mut old_link = None;
    match status {
        SymlinkStatus::Valid | SymlinkStatus::Missing => {}
        SymlinkStatus::NotSymlink => backup = Some(FileSystem::backup_rename(link_path)?),
        SymlinkStatus::Stale { .. } => {
            let link = SymlinkSnapshot::capture(link_path)?;
            FileSystem::remove_symlink(link_path)?;
            old_link = Some(link);
        }
    }

    FileSystem::create_relative_symlink(repo_item, link_path).map_err(|err| {
        let mut rollback = Rollback::default();
        if let Some(backup) = backup {
            rollback.attempt(fs::rename(&backup, link_path).map_err(|err| {
                LnkError::filesystem(format!("failed to restore backup: {err}")).with_path(&backup)
            }));
        }
        if let Some(link) = old_link {
            rollback.attempt(link.restore());
        }
        rollback.finish(err)
    })
}

/// Only "not there" counts as absent; a permission or I/O error is reported.
pub(crate) fn stored_item_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        // A parent that is a file also proves that the item does not exist.
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(err) => Err(
            LnkError::filesystem(format!("unable to access managed file: {err}")).with_path(path),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::SyncService;
    use crate::{
        git::Git,
        paths::{HostName, HostScope, RepoPath, RepoPathInput},
        test_support::TestDir,
    };

    fn repo_path(dir: &TestDir) -> RepoPath {
        RepoPath::resolve(RepoPathInput {
            lnk_home: Some(dir.path().to_path_buf()),
            xdg_config_home: None,
            home_dir: None,
        })
    }

    #[test]
    fn list_requires_initialized_repo() {
        let dir = TestDir::new("lnk-sync");
        let service = SyncService::new(repo_path(&dir), HostScope::Common);

        let err = service.list().unwrap_err();

        assert_eq!(err.kind(), &crate::error::ErrorKind::NotInitialized);
    }

    #[test]
    fn list_reads_common_and_host_indexes_separately() {
        let dir = TestDir::new("lnk-sync");
        Git::new(dir.path()).init().unwrap();
        fs::write(dir.join(".lnk"), ".bashrc\n").unwrap();
        fs::write(dir.join(".lnk.work"), ".zshrc\n").unwrap();

        let common = SyncService::new(repo_path(&dir), HostScope::Common);
        let host = SyncService::new(
            repo_path(&dir),
            HostScope::Host(HostName::new("work").unwrap()),
        );

        assert_eq!(common.list().unwrap(), vec![".bashrc".to_owned()]);
        assert_eq!(host.list().unwrap(), vec![".zshrc".to_owned()]);
    }
}
