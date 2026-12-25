//! Cloning into place without ever losing what was there before.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{Git, TimeoutKind, command};
use crate::{
    error::{LnkError, Result},
    fs::{RepoRelation, canonicalize, discard, normalize_absolute, repo_relation, unique_sibling},
    paths::home_dir_opt,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct CloneOutcome {
    /// The replaced directory, when the clone succeeded but it could not be deleted.
    pub leftover_backup: Option<PathBuf>,
}

impl Git {
    /// Clones `url` next to the repository path and swaps it in only on success.
    /// A relative `url` resolves against the current directory of the caller.
    pub fn clone_repo(&self, url: &str) -> Result<CloneOutcome> {
        let destination = normalize_absolute(&self.repo_path);
        // A symlinked home has two locations, and replacing either one loses data.
        let holds_home = |home: &Path| repo_relation(home, &destination) == RepoRelation::Inside;
        if home_dir_opt().is_some_and(|home| {
            holds_home(&home) || canonicalize(&home).is_ok_and(|real| holds_home(&real))
        }) {
            return Err(LnkError::git(
                "refusing to replace a directory that contains your home directory",
            )
            .with_path(destination)
            .with_suggestion("set LNK_HOME to a directory of its own"));
        }
        let parent = destination
            .parent()
            .ok_or_else(|| LnkError::git("clone path has no parent").with_path(&destination))?;
        fs::create_dir_all(parent).map_err(|err| {
            LnkError::filesystem(format!("failed to create directory: {err}")).with_path(parent)
        })?;

        let staging = unique_sibling(&destination, "lnk-clone");
        let staging_text = staging.to_str().ok_or_else(|| {
            LnkError::filesystem("repository path is not valid UTF-8").with_path(&destination)
        })?;
        if let Err(err) = command::run_git(
            Path::new("."),
            self.timeouts,
            TimeoutKind::Long,
            &["clone", "--", url, staging_text],
        ) {
            return Err(discard_staging(&staging, err));
        }

        let leftover_backup = swap_into_place(&staging, &destination)?;
        Git::with_timeouts(destination, self.timeouts).setup_upstream();
        Ok(CloneOutcome { leftover_backup })
    }
}

/// Returns the old directory's new name if it could not be deleted.
fn swap_into_place(staging: &Path, destination: &Path) -> Result<Option<PathBuf>> {
    let failed = |err: std::io::Error| {
        LnkError::filesystem(format!("failed to move the clone into place: {err}"))
            .with_path(destination)
    };
    match fs::symlink_metadata(destination) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return match fs::rename(staging, destination) {
                Ok(()) => Ok(None),
                Err(err) => Err(discard_staging(staging, failed(err))),
            };
        }
        Err(err) => return Err(discard_staging(staging, failed(err))),
    }

    let backup = unique_sibling(destination, "lnk-old");
    if let Err(err) = fs::rename(destination, &backup) {
        return Err(discard_staging(staging, failed(err)));
    }
    if let Err(err) = fs::rename(staging, destination) {
        let err = match fs::rename(&backup, destination) {
            Ok(()) => failed(err),
            Err(restore) => failed(err).with_suggestion(format!(
                "the previous directory is at {}: {restore}",
                backup.display()
            )),
        };
        return Err(discard_staging(staging, err));
    }

    Ok(discard(&backup).err().map(|_| backup))
}

fn discard_staging(staging: &Path, err: LnkError) -> LnkError {
    match discard(staging) {
        Err(cleanup) if cleanup.kind() != std::io::ErrorKind::NotFound => err.add_note(format!(
            "a partial clone remains at {}: {cleanup}",
            staging.display()
        )),
        _ => err,
    }
}
