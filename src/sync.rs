use std::fs;

use crate::{
    error::{LnkError, Result},
    fs::{FileSystem, RepoRelation, SymlinkStatus, repo_relation, storage_path_for_relative},
    git::{DiffColor, Git, StatusInfo},
    paths::{HostScope, RepoPath, home_dir},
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
    /// Restoring these would have replaced or written into the lnk repository.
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
        // `add -A` would record conflict markers as the resolution.
        if self.git.has_unresolved_conflicts()? {
            return Err(LnkError::git("repository has unresolved merge conflicts")
                .with_path(self.tracker.repo_path())
                .with_suggestion("resolve them and run 'git commit' there, then push again"));
        }
        let committed = self.git.has_changes()?;
        if committed {
            self.git.add_all()?;
            self.git.commit(message)?;
        }
        self.git.push()?;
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
        let storage_root = self.tracker.host_storage_path();

        for relative_path in items {
            let repo_item = storage_path_for_relative(&storage_root, &relative_path)?;
            if !stored_item_exists(&repo_item)? {
                info.missing.push(relative_path);
                continue;
            }

            let link_path = storage_path_for_relative(&home, &relative_path)?;
            let status = FileSystem::symlink_status(&link_path, &repo_item)?;
            if status == SymlinkStatus::Valid {
                continue;
            }
            if repo_relation(&link_path, self.tracker.repo_path()) != RepoRelation::Separate {
                info.refused.push(relative_path);
                continue;
            }
            match status {
                SymlinkStatus::Valid | SymlinkStatus::Missing => {}
                SymlinkStatus::NotSymlink => {
                    FileSystem::backup_rename(&link_path)?;
                    info.backed_up.push(relative_path.clone());
                }
                SymlinkStatus::Stale { .. } => FileSystem::remove_symlink(&link_path)?,
            }

            FileSystem::create_relative_symlink(&repo_item, &link_path)?;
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

/// Only "not there" counts as absent; a permission or I/O error is reported.
pub(crate) fn stored_item_exists(path: &std::path::Path) -> Result<bool> {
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
