use std::path::{Path, PathBuf};

use super::{
    AddInfo, AddMode, MutationService, PROGRESS_THRESHOLD, Rollback, basename,
    validate::ValidatedFile,
};
use crate::{
    error::Result,
    fs::{FileSystem, Moved},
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
                    return Err(self.undo_add(&validated[..index], &snapshot).finish(err));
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
            return Err(rollback.finish(err));
        }

        Ok(AddInfo { files, leftovers })
    }

    fn process_file(&self, file: &ValidatedFile) -> Result<Moved> {
        let moved = FileSystem::move_path(&file.source, &file.storage_path)?;
        let linked = FileSystem::create_relative_symlink(&file.storage_path, &file.source);
        if let Err(err) = linked {
            let mut rollback = Rollback::default();
            rollback.attempt(FileSystem::move_path(&file.storage_path, &file.source));
            return Err(rollback.finish(err));
        }
        if let Err(err) = self.tracker.add_managed_item(&file.relative) {
            return Err(self.restore_original(file).finish(err));
        }
        Ok(moved)
    }

    /// Replaces the symlink with the file it was made from.
    fn restore_original(&self, file: &ValidatedFile) -> Rollback {
        let mut rollback = Rollback::default();
        rollback.attempt(FileSystem::remove_symlink(&file.source));
        rollback.attempt(FileSystem::move_path(&file.storage_path, &file.source));
        rollback
    }

    fn undo_add(&self, done: &[ValidatedFile], snapshot: &IndexSnapshot) -> Rollback {
        let mut rollback = Rollback::default();
        for file in done.iter().rev() {
            rollback
                .failures
                .extend(self.restore_original(file).failures);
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
