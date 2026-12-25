use std::collections::BTreeSet;

use crate::{
    error::{LnkError, Result},
    fs::{FileSystem, SymlinkStatus, is_safe_link_path, storage_path_for_relative},
    git::Git,
    paths::{HostScope, RepoPath, home_dir},
    rollback::Rollback,
    sync::{SyncService, stored_item_exists},
    tracker::Tracker,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct DoctorService {
    git: Git,
    tracker: Tracker,
    sync: SyncService,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct DoctorResult {
    pub invalid_entries: Vec<String>,
    pub broken_symlinks: Vec<String>,
    pub backed_up: Vec<String>,
    /// Entries whose repair could damage the lnk repository, or reach outside
    /// storage or the home directory.
    pub unsafe_entries: Vec<String>,
}

impl DoctorResult {
    pub fn has_issues(&self) -> bool {
        self.total_issues() > 0
    }

    pub fn total_issues(&self) -> usize {
        self.invalid_entries.len() + self.broken_symlinks.len() + self.unsafe_entries.len()
    }
}

impl DoctorService {
    pub fn new(repo_path: RepoPath, host_scope: HostScope) -> Self {
        Self {
            git: Git::new(repo_path.as_path()),
            tracker: Tracker::new(repo_path.clone(), host_scope.clone()),
            sync: SyncService::new(repo_path, host_scope),
        }
    }

    pub fn preview(&self) -> Result<DoctorResult> {
        self.ensure_initialized()?;
        let items = self.tracker.managed_items()?;
        let storage_root = self.tracker.host_storage_path();
        let home = home_dir()?;
        let mut result = DoctorResult {
            invalid_entries: Vec::new(),
            broken_symlinks: Vec::new(),
            backed_up: Vec::new(),
            unsafe_entries: Vec::new(),
        };

        let mut seen = BTreeSet::new();
        for item in items {
            if !seen.insert(item.clone()) {
                continue;
            }
            if storage_path_for_relative(&storage_root, &item).is_err() {
                result.invalid_entries.push(item);
                continue;
            }
            let Ok(repo_item) = self.tracker.confined_storage_path(&item) else {
                result.unsafe_entries.push(item);
                continue;
            };
            if !stored_item_exists(&repo_item)? {
                result.invalid_entries.push(item);
                continue;
            }

            let link_path = storage_path_for_relative(&home, &item)?;
            if FileSystem::symlink_status(&link_path, &repo_item)? == SymlinkStatus::Valid {
                continue;
            }
            if is_safe_link_path(&link_path, &home, self.tracker.repo_path()) {
                result.broken_symlinks.push(item);
            } else {
                result.unsafe_entries.push(item);
            }
        }

        Ok(result)
    }

    pub fn fix(&self) -> Result<DoctorResult> {
        let mut result = self.preview()?;
        if !result.has_issues() {
            return Ok(result);
        }

        if !result.broken_symlinks.is_empty() {
            let restore = self
                .sync
                .restore_symlinks_for_items(result.broken_symlinks.clone())?;
            result.broken_symlinks = restore.restored;
            result.backed_up = restore.backed_up;
            result.unsafe_entries.extend(restore.refused);
        }

        if !result.invalid_entries.is_empty() {
            self.prune_invalid_entries(&result.invalid_entries)?;
        }

        Ok(result)
    }

    fn prune_invalid_entries(&self, invalid_entries: &[String]) -> Result<()> {
        let snapshot = self.tracker.snapshot()?;
        let kept = self
            .tracker
            .managed_items()?
            .into_iter()
            .filter(|item| !invalid_entries.contains(item))
            .collect::<Vec<_>>();
        self.tracker.write_managed_items(kept)?;
        self.commit_index(&cleaned_message(invalid_entries.len()))
            .map_err(|err| {
                let mut rollback = Rollback::default();
                rollback.attempt(self.tracker.restore(&snapshot));
                rollback.attempt(self.git.unstage(&[self.tracker.lnk_file_name()]));
                rollback.finish(err)
            })
    }

    fn commit_index(&self, message: &str) -> Result<()> {
        let index = self.tracker.lnk_file_name();
        self.git.add(&index)?;
        // Dropping an entry that was never committed restores the committed index.
        if self.git.has_staged_changes(&[index])? {
            self.git.commit(message)?;
        }
        Ok(())
    }

    fn ensure_initialized(&self) -> Result<()> {
        if self.git.is_git_repository() {
            Ok(())
        } else {
            Err(LnkError::not_initialized())
        }
    }
}

fn cleaned_message(count: usize) -> String {
    format!(
        "lnk: cleaned {count} invalid {}",
        if count == 1 { "entry" } else { "entries" }
    )
}

#[cfg(test)]
mod tests {
    use super::DoctorService;
    use crate::{
        paths::{HostScope, RepoPath, RepoPathInput},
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
    fn preview_requires_initialized_repo() {
        let dir = TestDir::new("lnk-doctor");
        let service = DoctorService::new(repo_path(&dir), HostScope::Common);

        let err = service.preview().unwrap_err();

        assert_eq!(err.kind(), &crate::error::ErrorKind::NotInitialized);
    }

    #[test]
    fn result_counts_invalid_entries_and_broken_symlinks() {
        let result = super::DoctorResult {
            invalid_entries: vec![".missing".to_owned()],
            broken_symlinks: vec![".bashrc".to_owned()],
            backed_up: Vec::new(),
            unsafe_entries: Vec::new(),
        };

        assert!(result.has_issues());
        assert_eq!(result.total_issues(), 2);
    }
}
