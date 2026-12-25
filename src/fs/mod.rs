use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::error::{LnkError, Result};

pub(crate) use self::locate::{
    RepoRelation, canonicalize, confined_storage_path, identity, is_physically_inside,
    is_safe_link_path, is_symlink, normalize_lexical, physical_location, repo_relation,
};
pub use self::locate::{normalize_absolute, relative_path, storage_path_for_relative};
pub(crate) use self::transfer::discard;

mod locate;
mod transfer;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct FileSystem;

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum SymlinkStatus {
    Valid,
    Missing,
    NotSymlink,
    Stale { actual_target: PathBuf },
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum EntryKind {
    File,
    Directory,
}

impl EntryKind {
    pub fn of(metadata: &fs::Metadata) -> Self {
        if metadata.is_dir() {
            Self::Directory
        } else {
            Self::File
        }
    }
}

/// The result of a successful move.
#[derive(Debug, Clone, Eq, PartialEq)]
#[must_use]
pub enum Moved {
    Complete,
    /// The destination is complete, but the old copy at this path could not be deleted.
    LeftBehind(PathBuf),
}

impl Moved {
    pub fn leftover(self) -> Option<PathBuf> {
        match self {
            Self::Complete => None,
            Self::LeftBehind(path) => Some(path),
        }
    }
}

/// A symlink's raw target, kept so that a removed link can be recreated exactly.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct SymlinkSnapshot {
    path: PathBuf,
    target: PathBuf,
    kind: EntryKind,
}

impl SymlinkSnapshot {
    pub(crate) fn capture(path: &Path) -> Result<Self> {
        let failed =
            |err| LnkError::filesystem(format!("unable to read symlink: {err}")).with_path(path);
        let metadata = fs::symlink_metadata(path).map_err(failed)?;
        Ok(Self {
            path: path.to_path_buf(),
            target: fs::read_link(path).map_err(failed)?,
            kind: symlink_kind(&metadata),
        })
    }

    pub(crate) fn restore(&self) -> Result<()> {
        symlink(&self.target, &self.path, self.kind).map_err(|err| {
            LnkError::filesystem(format!("failed to restore symlink: {err}")).with_path(&self.path)
        })
    }
}

impl FileSystem {
    pub fn validate_file_for_add(path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let metadata = Self::metadata_for_add(path)?;

        if metadata.file_type().is_symlink() {
            return Err(symlink_rejected(path));
        }
        if metadata.is_file() || metadata.is_dir() {
            return Ok(());
        }

        Err(LnkError::filesystem("cannot manage this type of file")
            .with_path(path)
            .with_suggestion("lnk can only manage regular files and directories"))
    }

    /// Metadata of `path` itself; a symlink is not followed.
    pub(crate) fn metadata_for_add(path: &Path) -> Result<fs::Metadata> {
        fs::symlink_metadata(path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                LnkError::filesystem("file or directory not found").with_path(path)
            } else {
                LnkError::filesystem(format!("unable to access file: {err}")).with_path(path)
            }
        })
    }

    /// Renames `src` to `dst`, copying when they are on different filesystems.
    pub fn move_path(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<Moved> {
        let src = src.as_ref();
        let dst = dst.as_ref();
        if let Some(parent) = dst.parent() {
            create_dir_all(parent)?;
        }
        match fs::rename(src, dst) {
            Ok(()) => Ok(Moved::Complete),
            Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
                transfer::move_across_devices(src, dst)
            }
            Err(err) => Err(LnkError::filesystem(format!(
                "failed to move file or directory: {err}"
            ))
            .with_path(src)),
        }
    }

    pub fn create_relative_symlink(
        target: impl AsRef<Path>,
        link_path: impl AsRef<Path>,
    ) -> Result<()> {
        let target = target.as_ref();
        let link_path = link_path.as_ref();
        let link_dir = link_path.parent().ok_or_else(|| {
            LnkError::filesystem("symlink path has no parent").with_path(link_path)
        })?;
        create_dir_all(link_dir)?;

        // The OS resolves a relative target from the physical directory of the link.
        let real_link_dir = canonicalize(link_dir).map_err(|err| {
            LnkError::filesystem(format!("failed to resolve directory: {err}")).with_path(link_dir)
        })?;
        let relative_target =
            relative_path(&real_link_dir, physical_location(target)).map_err(|err| {
                LnkError::filesystem(format!("unable to create relative symlink: {err}"))
                    .with_path(link_path)
            })?;
        let kind = if target.is_dir() {
            EntryKind::Directory
        } else {
            EntryKind::File
        };

        symlink(&relative_target, link_path, kind).map_err(|err| {
            LnkError::filesystem(format!("failed to create symlink: {err}")).with_path(link_path)
        })
    }

    /// Removes a symlink without touching its target.
    pub fn remove_symlink(path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let failed =
            |err| LnkError::filesystem(format!("failed to remove symlink: {err}")).with_path(path);
        let metadata = fs::symlink_metadata(path).map_err(failed)?;
        if !metadata.file_type().is_symlink() {
            return Err(LnkError::filesystem("path is not a symlink").with_path(path));
        }
        unlink(path).map_err(failed)
    }

    /// The physical path that the symlink at `link_path` points to.
    pub fn resolve_link(link_path: impl AsRef<Path>) -> Result<PathBuf> {
        let link_path = link_path.as_ref();
        let target = fs::read_link(link_path).map_err(|err| {
            LnkError::filesystem(format!("unable to read symlink: {err}")).with_path(link_path)
        })?;
        let link_dir = link_path.parent().unwrap_or_else(|| Path::new("."));
        let link_dir = canonicalize(link_dir).unwrap_or_else(|_| link_dir.to_path_buf());
        Ok(physical_location(&link_dir.join(target)))
    }

    pub fn symlink_status(
        link_path: impl AsRef<Path>,
        expected_target: impl AsRef<Path>,
    ) -> Result<SymlinkStatus> {
        let link_path = link_path.as_ref();
        let metadata = match fs::symlink_metadata(link_path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SymlinkStatus::Missing);
            }
            Err(err) => {
                return Err(
                    LnkError::filesystem(format!("unable to access file: {err}"))
                        .with_path(link_path),
                );
            }
        };

        if !metadata.file_type().is_symlink() {
            return Ok(SymlinkStatus::NotSymlink);
        }

        let actual = Self::resolve_link(link_path)?;
        if actual == physical_location(expected_target.as_ref()) {
            Ok(SymlinkStatus::Valid)
        } else {
            Ok(SymlinkStatus::Stale {
                actual_target: actual,
            })
        }
    }

    pub fn backup_rename(path: impl AsRef<Path>) -> Result<PathBuf> {
        let path = path.as_ref();
        let backup = backup_path(path);
        match fs::symlink_metadata(&backup) {
            Ok(_) => {
                return Err(LnkError::filesystem("backup path already exists")
                    .with_path(&backup)
                    .with_suggestion("move or remove the existing .lnk-backup file first"));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(
                    LnkError::filesystem(format!("failed to check backup path: {err}"))
                        .with_path(&backup),
                );
            }
        }
        fs::rename(path, &backup).map_err(|err| {
            LnkError::filesystem(format!("failed to rename backup: {err}")).with_path(path)
        })?;
        Ok(backup)
    }
}

/// A not-yet-used name next to `path`, on the same filesystem.
pub(crate) fn unique_sibling(path: &Path, label: &str) -> PathBuf {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{label}-{}-{nanos}-{id}", std::process::id()));
    path.with_file_name(name)
}

/// Deletes the directories that a removed item left empty, up to but not including `root`.
pub(crate) fn prune_empty_parents(path: &Path, root: &Path) {
    for dir in path
        .ancestors()
        .skip(1)
        .take_while(|dir| *dir != root && dir.starts_with(root))
    {
        // `remove_dir` refuses a directory with content, which ends the walk.
        if fs::remove_dir(dir).is_err() {
            return;
        }
    }
}

pub(crate) fn symlink_rejected(path: &Path) -> LnkError {
    LnkError::filesystem("cannot add a symbolic link")
        .with_path(path)
        .with_suggestion("lnk manages real files and directories; add the link's target instead")
}

fn create_dir_all(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|err| {
        LnkError::filesystem(format!("failed to create directory: {err}")).with_path(path)
    })
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lnk-backup");
    path.with_file_name(name)
}

#[cfg(unix)]
fn symlink(target: &Path, link_path: &Path, _kind: EntryKind) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link_path)
}

#[cfg(windows)]
fn symlink(target: &Path, link_path: &Path, kind: EntryKind) -> std::io::Result<()> {
    match kind {
        EntryKind::Directory => std::os::windows::fs::symlink_dir(target, link_path),
        EntryKind::File => std::os::windows::fs::symlink_file(target, link_path),
    }
}

#[cfg(unix)]
fn symlink_kind(_metadata: &fs::Metadata) -> EntryKind {
    EntryKind::File
}

#[cfg(windows)]
fn symlink_kind(metadata: &fs::Metadata) -> EntryKind {
    use std::os::windows::fs::FileTypeExt;

    if metadata.file_type().is_symlink_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

#[cfg(unix)]
fn unlink(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path)
}

#[cfg(windows)]
fn unlink(path: &Path) -> std::io::Result<()> {
    match symlink_kind(&fs::symlink_metadata(path)?) {
        EntryKind::Directory => fs::remove_dir(path),
        EntryKind::File => fs::remove_file(path),
    }
}
