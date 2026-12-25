//! Read-only checks that run before `add` changes anything.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use super::{AddMode, MutationService, relative_string};
use crate::{
    error::{LnkError, Result},
    fs::{
        FileSystem, RepoRelation, identity, is_physically_inside, physical_location, repo_relation,
        storage_path_for_relative, symlink_rejected,
    },
    paths::{HostScope, ManagedPathContext},
    tracker::{all_managed_items, is_layout_path},
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) struct ValidatedFile {
    pub(super) source: PathBuf,
    pub(super) relative: String,
    pub(super) storage_path: PathBuf,
}

/// Index entries of this scope and of every scope.
struct Managed {
    active: BTreeSet<String>,
    all: BTreeSet<String>,
}

impl MutationService {
    pub(super) fn collect_add_files(
        &self,
        paths: &[String],
        mode: AddMode,
    ) -> Result<Vec<PathBuf>> {
        let ctx = self.path_context()?;
        let managed = self.managed()?;
        let mut files = Vec::new();
        for path in paths {
            let absolute = ctx.absolute_path(path)?;
            let metadata = FileSystem::metadata_for_add(&absolute)?;
            if metadata.file_type().is_symlink() {
                let relative = relative_string(&ctx.relative_path_for(&absolute)?)?;
                return Err(if managed.active.contains(&relative) {
                    LnkError::already_managed(relative)
                } else {
                    symlink_rejected(&absolute)
                });
            }
            if mode == AddMode::Recursive && metadata.is_dir() {
                // Refuse the root before walking it, not file by file.
                self.check_location(&ctx, &managed, &absolute)?;
                collect_directory_files(&absolute, &mut files)?;
            } else {
                files.push(absolute);
            }
        }

        if files.is_empty() {
            return Err(LnkError::filesystem("no files found to add"));
        }
        Ok(files)
    }

    pub(super) fn validate_files(&self, files: &[PathBuf]) -> Result<Vec<ValidatedFile>> {
        let ctx = self.path_context()?;
        let managed = self.managed()?;
        let mut names = BTreeSet::new();
        let mut identities = BTreeSet::new();
        let mut validated = Vec::with_capacity(files.len());

        for source in files {
            FileSystem::validate_file_for_add(source)?;
            let relative = self.check_location(&ctx, &managed, source)?;
            let file_identity = identity(source).map_err(|err| {
                LnkError::filesystem(format!("unable to access file: {err}")).with_path(source)
            })?;
            // Identity catches other spellings, as on a case-insensitive filesystem.
            if !names.insert(relative.clone()) || !identities.insert(file_identity) {
                return Err(LnkError::already_managed(relative)
                    .with_suggestion("the same file is listed more than once"));
            }
            if source.is_dir() {
                check_directory(&managed, &ctx.home_dir, source, &relative)?;
            }
            let storage_path = self.tracker.confined_storage_path(&relative)?;
            if path_exists(&storage_path)? {
                return Err(LnkError::filesystem("storage path already exists")
                    .with_path(&storage_path)
                    .with_suggestion(
                        "check whether this file or its parent directory is already managed \
                         with 'lnk list' or 'lnk doctor'",
                    ));
            }
            validated.push(ValidatedFile {
                source: source.clone(),
                relative,
                storage_path,
            });
        }

        for file in &validated {
            // A symlinked parent has other ancestors than its spelling shows.
            let location = physical_location(&file.source);
            let mut parents = file
                .source
                .ancestors()
                .skip(1)
                .chain(location.ancestors().skip(1));
            if parents.any(|dir| {
                identity(dir).is_ok_and(|dir_identity| identities.contains(&dir_identity))
            }) {
                return Err(LnkError::filesystem("paths in this command overlap")
                    .with_path(&file.source)
                    .with_suggestion("add either the directory or the files inside it, not both"));
            }
        }

        Ok(validated)
    }

    fn managed(&self) -> Result<Managed> {
        Ok(Managed {
            active: self.tracker.managed_items()?.into_iter().collect(),
            all: all_managed_items(self.repo_path.as_path())?,
        })
    }

    /// Checks where `source` is, and returns its index entry.
    fn check_location(
        &self,
        ctx: &ManagedPathContext,
        managed: &Managed,
        source: &Path,
    ) -> Result<String> {
        let relative_path = ctx.relative_name_for(source)?;
        let relative = relative_string(&relative_path)?;
        if relative.contains(['\n', '\r']) {
            return Err(
                LnkError::filesystem("file names with line breaks cannot be managed")
                    .with_path(source),
            );
        }
        if managed.active.contains(&relative) {
            return Err(LnkError::already_managed(relative));
        }
        if let Some(parent) = relative_path
            .ancestors()
            .skip(1)
            .filter_map(|parent| relative_string(parent).ok())
            .find(|parent| managed.all.contains(parent))
        {
            return Err(
                LnkError::already_managed(&relative).with_suggestion(format!(
                    "its parent directory '{parent}' is already managed; see 'lnk list --all'"
                )),
            );
        }
        ctx.relative_path_for(source)?;
        match repo_relation(source, self.repo_path.as_path()) {
            RepoRelation::Inside => {
                return Err(
                    LnkError::filesystem("cannot add a path inside the lnk repository")
                        .with_path(source),
                );
            }
            RepoRelation::Contains => {
                return Err(LnkError::filesystem(
                    "cannot add a directory that contains the lnk repository",
                )
                .with_path(source));
            }
            RepoRelation::Separate => {}
        }
        if is_reserved(&relative, &self.host_scope) {
            return Err(
                LnkError::filesystem("name is reserved for the lnk repository layout")
                    .with_path(source),
            );
        }
        Ok(relative)
    }
}

/// Names that would collide with git metadata, the indexes, the bootstrap
/// script or host storage. Compared without case for case-insensitive disks.
fn is_reserved(relative: &str, scope: &HostScope) -> bool {
    let relative = relative.to_lowercase();
    if relative.split('/').any(|name| name == ".git") {
        return true;
    }
    *scope == HostScope::Common
        && (is_layout_path(&relative) || relative.split('/').next() == Some("bootstrap.sh"))
}

/// A directory moved as one item must not break links or hold a repository.
fn check_directory(managed: &Managed, home: &Path, source: &Path, relative: &str) -> Result<()> {
    let prefix = format!("{relative}/");
    if managed.all.iter().any(|item| {
        item.starts_with(&prefix)
            // The entry may name this directory through a symlink or in another case.
            || storage_path_for_relative(home, item)
                .is_ok_and(|path| is_physically_inside(&path, source))
    }) {
        return Err(LnkError::already_managed(relative)
            .with_suggestion("it holds files that are already managed; see 'lnk list --all'"));
    }
    if let Some(nested) = find_git_entry(source)? {
        return Err(
            LnkError::filesystem("directory contains a nested Git repository")
                .with_path(nested)
                .with_suggestion(
                    "Git cannot track a repository inside another one; \
                     use --recursive to add its files individually",
                ),
        );
    }
    if !contains_file(source)? {
        return Err(LnkError::filesystem("cannot manage an empty directory")
            .with_path(source)
            .with_suggestion("Git does not store empty directories; add a file to it first"));
    }
    Ok(())
}

/// Whether anything below `dir` is not a directory, so that Git can store it.
fn contains_file(dir: &Path) -> Result<bool> {
    for entry in sorted_entries(dir)? {
        let path = entry.path();
        let file_type = entry.file_type().map_err(|err| walk_failed(&path, &err))?;
        if !file_type.is_dir() || contains_file(&path)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn find_git_entry(dir: &Path) -> Result<Option<PathBuf>> {
    for entry in sorted_entries(dir)? {
        if is_git_entry(&entry) {
            return Ok(Some(entry.path()));
        }
        if entry
            .file_type()
            .map_err(|err| walk_failed(dir, &err))?
            .is_dir()
            && let Some(found) = find_git_entry(&entry.path())?
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Regular files below `dir`; symlinks would break if moved, so they stay.
fn collect_directory_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in sorted_entries(dir)? {
        if is_git_entry(&entry) {
            continue;
        }
        let path = entry.path();
        let file_type = entry.file_type().map_err(|err| walk_failed(&path, &err))?;
        if file_type.is_dir() {
            collect_directory_files(&path, files)?;
        } else if file_type.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

fn is_git_entry(entry: &fs::DirEntry) -> bool {
    entry.file_name().eq_ignore_ascii_case(".git")
}

fn sorted_entries(dir: &Path) -> Result<Vec<fs::DirEntry>> {
    let mut entries = fs::read_dir(dir)
        .and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>())
        .map_err(|err| walk_failed(dir, &err))?;
    entries.sort_by_key(fs::DirEntry::path);
    Ok(entries)
}

fn walk_failed(path: &Path, err: &std::io::Error) -> LnkError {
    LnkError::filesystem(format!("failed to walk directory: {err}")).with_path(path)
}

fn path_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => {
            Err(LnkError::filesystem(format!("failed to check path: {err}")).with_path(path))
        }
    }
}
