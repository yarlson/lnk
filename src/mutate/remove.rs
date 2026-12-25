use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use super::{ForceRemoveInfo, MutationService, RemoveInfo, Rollback, basename, relative_string};
use crate::{
    error::{LnkError, Result},
    fs::{
        EntryKind, FileSystem, SymlinkSnapshot, SymlinkStatus, canonicalize, discard,
        physical_location, storage_path_for_relative,
    },
    paths::HostScope,
};

/// A tracked entry and its two locations.
struct TrackedItem {
    source: PathBuf,
    relative: String,
    storage_path: PathBuf,
}

impl MutationService {
    pub fn remove(&self, path: &str) -> Result<RemoveInfo> {
        self.ensure_initialized()?;
        let item = self.tracked_item(path)?;
        match FileSystem::symlink_status(&item.source, &item.storage_path)? {
            SymlinkStatus::Valid => {}
            SymlinkStatus::Missing => {
                return Err(
                    LnkError::filesystem("file or directory not found").with_path(&item.source)
                );
            }
            SymlinkStatus::NotSymlink | SymlinkStatus::Stale { .. } => {
                return Err(LnkError::not_managed(&item.source));
            }
        }
        // Check the stored copy before the link that leads to it goes away.
        let kind = EntryKind::of(&fs::symlink_metadata(&item.storage_path).map_err(|err| {
            let message = if err.kind() == ErrorKind::NotFound {
                "managed file is missing from the repository".to_owned()
            } else {
                format!("unable to access managed file: {err}")
            };
            LnkError::filesystem(message)
                .with_path(&item.storage_path)
                .with_suggestion("run 'lnk doctor', or 'lnk rm --force' to drop the entry")
        })?);

        let snapshot = self.tracker.snapshot()?;
        let link = SymlinkSnapshot::capture(&item.source)?;
        FileSystem::remove_symlink(&item.source)?;
        let moved = match FileSystem::move_path(&item.storage_path, &item.source) {
            Ok(moved) => moved,
            Err(err) => {
                let mut rollback = Rollback::default();
                rollback.attempt(link.restore());
                return Err(rollback.finish(err));
            }
        };
        let put_back = || {
            let mut rollback = Rollback::default();
            rollback.attempt(FileSystem::move_path(&item.source, &item.storage_path));
            rollback.attempt(link.restore());
            rollback
        };

        if let Err(err) = self.tracker.remove_managed_item(&item.relative) {
            return Err(put_back().finish(err));
        }
        if let Err(err) = self.commit_remove(&item.relative, kind) {
            let mut rollback = put_back();
            rollback.attempt(self.tracker.restore(&snapshot));
            rollback.attempt(self.git.unstage(&self.changed_paths(&item.relative)));
            return Err(rollback.finish(err));
        }

        Ok(RemoveInfo {
            leftover: moved.leftover(),
        })
    }

    /// Drops the entry and the stored copy. Only a link into this scope's
    /// storage is removed from the home directory.
    pub fn remove_force(&self, path: &str) -> Result<ForceRemoveInfo> {
        self.ensure_initialized()?;
        let item = self.tracked_item(path)?;
        let snapshot = self.tracker.snapshot()?;
        let mut kept = None;
        let link = match fs::symlink_metadata(&item.source) {
            Ok(metadata) if metadata.file_type().is_symlink() && self.is_own_link(&item)? => {
                let link = SymlinkSnapshot::capture(&item.source)?;
                FileSystem::remove_symlink(&item.source)?;
                Some(link)
            }
            Ok(_) => {
                kept = Some(item.source.clone());
                None
            }
            Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                None
            }
            Err(err) => {
                return Err(
                    LnkError::filesystem(format!("unable to access file: {err}"))
                        .with_path(&item.source),
                );
            }
        };

        if let Err(err) = self.commit_force_remove(&item) {
            let mut rollback = Rollback::default();
            if let Some(link) = &link {
                rollback.attempt(link.restore());
            }
            rollback.attempt(self.tracker.restore(&snapshot));
            rollback.attempt(self.git.unstage(&self.changed_paths(&item.relative)));
            return Err(rollback.finish(err));
        }

        match discard(&item.storage_path) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(LnkError::filesystem(format!(
                "tracking was removed, but the stored copy could not be deleted: {err}"
            ))
            .with_path(&item.storage_path)),
            _ => Ok(ForceRemoveInfo { kept }),
        }
    }

    fn tracked_item(&self, path: &str) -> Result<TrackedItem> {
        let ctx = self.path_context()?;
        let source = ctx.absolute_path(path);
        let relative = relative_string(&ctx.relative_path_for(&source)?)?;
        if !self.tracker.managed_items()?.contains(&relative) {
            return Err(LnkError::not_managed(relative));
        }
        if self.is_repository_metadata(&relative) {
            return Err(
                LnkError::filesystem("refusing to remove lnk repository metadata")
                    .with_path(relative)
                    .with_suggestion("delete this line from the index file by hand"),
            );
        }
        let storage_path = storage_path_for_relative(self.tracker.host_storage_path(), &relative)?;
        Ok(TrackedItem {
            source,
            relative,
            storage_path,
        })
    }

    /// Entries whose removal would delete git data, an index or host storage.
    fn is_repository_metadata(&self, relative: &str) -> bool {
        let relative = relative.to_lowercase();
        if relative.split('/').any(|name| name == ".git") {
            return true;
        }
        if self.host_scope != HostScope::Common {
            return false;
        }
        let root = relative.split('/').next().unwrap_or_default();
        root == ".lnk"
            || root.starts_with(".lnk.")
            || root.strip_suffix(".lnk").is_some_and(|host| {
                self.repo_path
                    .as_path()
                    .join(format!(".lnk.{host}"))
                    .is_file()
            })
    }

    /// Whether the link at the home path leads into this scope's storage.
    fn is_own_link(&self, item: &TrackedItem) -> Result<bool> {
        let target = FileSystem::resolve_link(&item.source)?;
        if target == physical_location(&item.storage_path) {
            return Ok(true);
        }
        let root = self.tracker.host_storage_path();
        let root = canonicalize(&root).unwrap_or(root);
        Ok(target.strip_prefix(root).is_ok_and(|inside| {
            let first = inside.components().next();
            // Common storage is the repository root, which also holds host storage.
            first.is_some_and(|first| {
                let name = Path::new(&first).to_string_lossy().to_lowercase();
                self.host_scope != HostScope::Common || (name != ".git" && !name.ends_with(".lnk"))
            })
        }))
    }

    fn changed_paths(&self, relative: &str) -> [String; 2] {
        [self.git_path(relative), self.tracker.lnk_file_name()]
    }

    fn commit_remove(&self, relative: &str, kind: EntryKind) -> Result<()> {
        self.git.remove(&self.git_path(relative), kind)?;
        self.git.add(&self.tracker.lnk_file_name())?;
        self.commit_if_staged(relative, &format!("lnk: removed {}", basename(relative)))
    }

    fn commit_force_remove(&self, item: &TrackedItem) -> Result<()> {
        self.tracker.remove_managed_item(&item.relative)?;
        self.git
            .remove(&self.git_path(&item.relative), EntryKind::Directory)?;
        self.git.add(&self.tracker.lnk_file_name())?;
        self.commit_if_staged(
            &item.relative,
            &format!("lnk: force removed {}", basename(&item.relative)),
        )
    }

    /// An entry that was never committed leaves nothing to commit.
    fn commit_if_staged(&self, relative: &str, message: &str) -> Result<()> {
        if self.git.has_staged_changes(&self.changed_paths(relative))? {
            self.git.commit(message)?;
        }
        Ok(())
    }
}
