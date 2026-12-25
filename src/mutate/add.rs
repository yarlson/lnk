use std::path::{Path, PathBuf};

use super::{
    AddInfo, AddMode, MutationService, PROGRESS_THRESHOLD, basename, validate::ValidatedFile,
};
use crate::{
    error::Result,
    fs::{FileSystem, Moved, prune_empty_parents},
    rollback::Rollback,
    tracker::IndexSnapshot,
};

type Progress<'a> = Option<&'a mut dyn FnMut(usize, usize, &Path)>;

impl MutationService {
    pub fn preview_add(&self, paths: &[String], mode: AddMode) -> Result<Vec<PathBuf>> {
        self.ensure_initialized()?;
        let files = self.collect_add_files(paths, mode)?;
        self.validate_files(&files)?;
        Ok(files)
    }

    pub fn add(
        &self,
        paths: &[String],
        mode: AddMode,
        mut progress: Progress<'_>,
    ) -> Result<AddInfo> {
        self.ensure_initialized()?;
        let files = self.collect_add_files(paths, mode)?;
        let validated = self.validate_files(&files)?;
        let snapshot = self.tracker.snapshot()?;
        let mut leftovers = Vec::new();

        for (index, file) in validated.iter().enumerate() {
            if validated.len() > PROGRESS_THRESHOLD
                && let Some(callback) = progress.as_deref_mut()
            {
                callback(index + 1, validated.len(), &file.source);
            }
            match self.process_file(file) {
                Ok(moved) => leftovers.extend(moved.leftover()),
                Err(err) => {
                    let mut rollback = self.undo_add(&validated[..index], &snapshot);
                    rollback.left_behind(leftovers);
                    return Err(rollback.finish(err));
                }
            }
        }

        if let Err(err) = self.commit_files(&validated, mode) {
            let mut rollback = self.undo_add(&validated, &snapshot);
            let mut staged = validated
                .iter()
                .map(|file| self.git_path(&file.relative))
                .collect::<Vec<_>>();
            staged.push(self.tracker.lnk_file_name());
            rollback.attempt(self.git.unstage(&staged));
            rollback.left_behind(leftovers);
            return Err(rollback.finish(err));
        }

        Ok(AddInfo { files, leftovers })
    }

    fn process_file(&self, file: &ValidatedFile) -> Result<Moved> {
        let moved = match FileSystem::move_path(&file.source, &file.storage_path) {
            Ok(moved) => moved,
            Err(err) => {
                self.prune_storage(&file.storage_path);
                return Err(err);
            }
        };
        let linked = FileSystem::create_relative_symlink(&file.storage_path, &file.source);
        if let Err(err) = linked {
            let mut rollback = self.return_from_storage(file);
            rollback.left_behind(moved.leftover());
            return Err(rollback.finish(err));
        }
        if let Err(err) = self.tracker.add_managed_item(&file.relative) {
            let mut rollback = self.restore_original(file);
            rollback.left_behind(moved.leftover());
            return Err(rollback.finish(err));
        }
        Ok(moved)
    }

    /// Replaces the symlink with the file it was made from.
    fn restore_original(&self, file: &ValidatedFile) -> Rollback {
        let mut rollback = Rollback::default();
        // Something other than the link at this path must not be overwritten.
        if rollback.attempt(FileSystem::remove_symlink(&file.source)) {
            rollback.merge(self.return_from_storage(file));
        }
        rollback
    }

    fn return_from_storage(&self, file: &ValidatedFile) -> Rollback {
        let mut rollback = Rollback::default();
        rollback.attempt_move(FileSystem::move_path(&file.storage_path, &file.source));
        self.prune_storage(&file.storage_path);
        rollback
    }

    /// An empty directory in storage would block a later `add` of that directory.
    pub(super) fn prune_storage(&self, storage_path: &Path) {
        prune_empty_parents(storage_path, &self.tracker.host_storage_path());
    }

    fn undo_add(&self, done: &[ValidatedFile], snapshot: &IndexSnapshot) -> Rollback {
        let mut rollback = Rollback::default();
        for file in done.iter().rev() {
            rollback.merge(self.restore_original(file));
        }
        rollback.attempt(self.tracker.restore(snapshot));
        rollback
    }

    fn commit_files(&self, files: &[ValidatedFile], mode: AddMode) -> Result<()> {
        for file in files {
            self.git.add(&self.git_path(&file.relative))?;
        }
        self.git.add(&self.tracker.lnk_file_name())?;

        let message = match (files, mode) {
            ([file], AddMode::AsGiven) => format!("lnk: added {}", basename(&file.relative)),
            (_, AddMode::Recursive) => {
                format!("lnk: added {} files recursively", files.len())
            }
            (_, AddMode::AsGiven) => format!("lnk: added {} files", files.len()),
        };
        self.git.commit(&message)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::ValidatedFile;
    use crate::{
        error::LnkError,
        mutate::MutationService,
        paths::{HostScope, RepoPath, RepoPathInput},
        test_support::TestDir,
    };

    #[test]
    fn undo_never_overwrites_a_file_that_replaced_the_link() {
        let dir = TestDir::new("lnk-mutate");
        let repo = dir.join("lnk");
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join(".vimrc"), "stored").unwrap();
        fs::write(dir.join(".vimrc"), "newer").unwrap();
        let repo_path = RepoPath::resolve(RepoPathInput {
            lnk_home: Some(repo.clone()),
            xdg_config_home: None,
            home_dir: None,
        });
        let file = ValidatedFile {
            source: dir.join(".vimrc"),
            relative: ".vimrc".to_owned(),
            storage_path: repo.join(".vimrc"),
        };

        let err = MutationService::new(repo_path, HostScope::Common)
            .restore_original(&file)
            .finish(LnkError::git("commit failed"));

        assert_eq!(fs::read_to_string(&file.source).unwrap(), "newer");
        assert_eq!(fs::read_to_string(&file.storage_path).unwrap(), "stored");
        assert!(err.suggestion().unwrap().contains("not a symlink"));
    }
}
