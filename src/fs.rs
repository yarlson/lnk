use std::{
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
};

use crate::error::{LnkError, Result};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct FileSystem;

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum SymlinkStatus {
    Valid,
    Missing,
    NotSymlink,
    Stale { actual_target: PathBuf },
}

impl FileSystem {
    pub fn validate_file_for_add(path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let metadata = fs::metadata(path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                LnkError::filesystem("file or directory not found").with_path(path)
            } else {
                LnkError::filesystem(format!("unable to access file: {err}")).with_path(path)
            }
        })?;

        if metadata.is_file() || metadata.is_dir() {
            return Ok(());
        }

        Err(LnkError::filesystem("cannot manage this type of file")
            .with_path(path)
            .with_suggestion("lnk can only manage regular files and directories"))
    }

    pub fn validate_symlink_for_remove(
        link_path: impl AsRef<Path>,
        repo_path: impl AsRef<Path>,
    ) -> Result<()> {
        let link_path = link_path.as_ref();
        let metadata = fs::symlink_metadata(link_path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                LnkError::filesystem("file or directory not found").with_path(link_path)
            } else {
                LnkError::filesystem(format!("unable to access file: {err}")).with_path(link_path)
            }
        })?;

        if !metadata.file_type().is_symlink() {
            return Err(not_managed(link_path));
        }

        let target = fs::read_link(link_path).map_err(|err| {
            LnkError::filesystem(format!("unable to read symlink: {err}")).with_path(link_path)
        })?;
        let resolved = resolve_link_target(link_path, &target);
        let repo_path = normalize_absolute(repo_path.as_ref());

        if resolved == repo_path || resolved.starts_with(&repo_path) {
            Ok(())
        } else {
            Err(not_managed(link_path))
        }
    }

    pub fn move_path(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> Result<()> {
        let src = src.as_ref();
        let dst = dst.as_ref();
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                LnkError::filesystem(format!("failed to create directory: {err}")).with_path(parent)
            })?;
        }
        fs::rename(src, dst).map_err(|err| {
            LnkError::filesystem(format!("failed to move file or directory: {err}")).with_path(src)
        })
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
        let relative_target = relative_path(link_dir, target).map_err(|err| {
            LnkError::filesystem(format!("unable to create relative symlink: {err}"))
                .with_path(link_path)
        })?;

        if let Some(parent) = link_path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                LnkError::filesystem(format!("failed to create directory: {err}")).with_path(parent)
            })?;
        }

        symlink(&relative_target, link_path).map_err(|err| {
            LnkError::filesystem(format!("failed to create symlink: {err}")).with_path(link_path)
        })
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

        let target = fs::read_link(link_path).map_err(|err| {
            LnkError::filesystem(format!("unable to read symlink: {err}")).with_path(link_path)
        })?;
        let actual = resolve_link_target(link_path, &target);
        let expected = normalize_absolute(expected_target.as_ref());

        if actual == expected {
            Ok(SymlinkStatus::Valid)
        } else {
            Ok(SymlinkStatus::Stale {
                actual_target: target,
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

pub fn storage_path_for_relative(
    storage_root: impl AsRef<Path>,
    relative_path: impl AsRef<Path>,
) -> Result<PathBuf> {
    let storage_root = storage_root.as_ref();
    let relative_path = relative_path.as_ref();
    if relative_path.is_absolute() {
        return Err(path_escape(relative_path));
    }

    let mut out = storage_root.to_path_buf();
    for component in relative_path.components() {
        match component {
            Component::Normal(value) => out.push(value),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(path_escape(relative_path));
            }
        }
    }

    Ok(out)
}

pub fn relative_path(from_dir: impl AsRef<Path>, target: impl AsRef<Path>) -> Result<PathBuf> {
    let from = normalize_absolute(from_dir.as_ref());
    let target = normalize_absolute(target.as_ref());
    diff_paths(&from, &target)
        .ok_or_else(|| LnkError::filesystem("failed to calculate relative path"))
}

pub fn normalize_absolute(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    normalize_lexical(&absolute)
}

fn diff_paths(from: &Path, target: &Path) -> Option<PathBuf> {
    let from_parts = normal_components(from)?;
    let target_parts = normal_components(target)?;
    let common = from_parts
        .iter()
        .zip(target_parts.iter())
        .take_while(|(left, right)| left == right)
        .count();

    let mut out = PathBuf::new();
    for _ in common..from_parts.len() {
        out.push("..");
    }
    for part in &target_parts[common..] {
        out.push(part);
    }

    if out.as_os_str().is_empty() {
        out.push(".");
    }
    Some(out)
}

fn normal_components(path: &Path) -> Option<Vec<OsString>> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => parts.push(prefix.as_os_str().to_os_string()),
            Component::RootDir | Component::CurDir => {}
            Component::Normal(value) => parts.push(value.to_os_string()),
            Component::ParentDir => return None,
        }
    }
    Some(parts)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(Path::new("/")),
            Component::CurDir => {}
            Component::Normal(value) => out.push(value),
            Component::ParentDir => {
                out.pop();
            }
        }
    }
    out
}

fn resolve_link_target(link_path: &Path, target: &Path) -> PathBuf {
    let absolute = if target.is_absolute() {
        target.to_path_buf()
    } else {
        link_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(target)
    };
    normalize_lexical(&absolute)
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lnk-backup");
    path.with_file_name(name)
}

fn path_escape(path: &Path) -> LnkError {
    LnkError::filesystem("managed path escapes storage root")
        .with_path(path)
        .with_suggestion("use a path inside the managed storage root")
}

fn not_managed(path: &Path) -> LnkError {
    LnkError::filesystem("file is not managed by lnk")
        .with_path(path)
        .with_suggestion("use 'lnk add' to manage this file first")
}

#[cfg(unix)]
fn symlink(target: &Path, link_path: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link_path)
}

#[cfg(windows)]
fn symlink(target: &Path, link_path: &Path) -> std::io::Result<()> {
    if fs::metadata(target)
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false)
    {
        std::os::windows::fs::symlink_dir(target, link_path)
    } else {
        std::os::windows::fs::symlink_file(target, link_path)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::{FileSystem, SymlinkStatus, relative_path, storage_path_for_relative};
    use crate::{error::ErrorKind, test_support::TestDir};

    #[test]
    fn relative_symlink_creation_and_validation_use_real_symlinks() {
        let root = TestDir::new("lnk-fs");
        let storage = root.join("repo/.bashrc");
        let link = root.join("home/.bashrc");
        fs::create_dir_all(storage.parent().unwrap()).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::write(&storage, "export PATH").unwrap();

        FileSystem::create_relative_symlink(&storage, &link).unwrap();

        let raw_target = fs::read_link(&link).unwrap();
        assert!(!raw_target.is_absolute());
        assert_eq!(
            FileSystem::symlink_status(&link, &storage).unwrap(),
            SymlinkStatus::Valid
        );
        FileSystem::validate_symlink_for_remove(&link, root.join("repo")).unwrap();
    }

    #[test]
    fn validation_accepts_files_and_directories_and_rejects_missing_paths() {
        let root = TestDir::new("lnk-fs");
        let file = root.join(".bashrc");
        let dir = root.join(".config");
        fs::write(&file, "export PATH").unwrap();
        fs::create_dir(&dir).unwrap();

        FileSystem::validate_file_for_add(&file).unwrap();
        FileSystem::validate_file_for_add(&dir).unwrap();

        let err = FileSystem::validate_file_for_add(root.join(".missing")).unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::FileSystem);
        assert_eq!(err.message(), "file or directory not found");
    }

    #[test]
    fn relative_path_calculation_is_home_portable_shape() {
        let root = TestDir::new("lnk-fs");
        let link_dir = root.join("home/.config");
        let target = root.join("repo/.config/app.toml");
        fs::create_dir_all(&link_dir).unwrap();
        fs::create_dir_all(target.parent().unwrap()).unwrap();

        assert_eq!(
            relative_path(&link_dir, &target).unwrap(),
            PathBuf::from("../../repo/.config/app.toml")
        );
    }

    #[test]
    fn symlink_status_detects_missing_stale_and_real_file() {
        let root = TestDir::new("lnk-fs");
        let expected = root.join("repo/.vimrc");
        let other = root.join("repo/.other");
        let link = root.join("home/.vimrc");
        fs::create_dir_all(expected.parent().unwrap()).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::write(&expected, "set number").unwrap();
        fs::write(&other, "set relativenumber").unwrap();

        assert_eq!(
            FileSystem::symlink_status(&link, &expected).unwrap(),
            SymlinkStatus::Missing
        );

        FileSystem::create_relative_symlink(&other, &link).unwrap();
        assert!(matches!(
            FileSystem::symlink_status(&link, &expected).unwrap(),
            SymlinkStatus::Stale { .. }
        ));

        fs::remove_file(&link).unwrap();
        fs::write(&link, "real").unwrap();
        assert_eq!(
            FileSystem::symlink_status(&link, &expected).unwrap(),
            SymlinkStatus::NotSymlink
        );
    }

    #[test]
    fn storage_path_rejects_escape_entries() {
        let root = TestDir::new("lnk-fs");

        assert_eq!(
            storage_path_for_relative(root.path(), ".config/app").unwrap(),
            root.join(".config/app")
        );

        let err = storage_path_for_relative(root.path(), "../outside").unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::FileSystem);

        let err = storage_path_for_relative(root.path(), "/absolute").unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::FileSystem);
    }

    #[test]
    fn remove_validation_rejects_prefix_escape() {
        let root = TestDir::new("lnk-fs");
        let repo = root.join("repo");
        let outside = root.join("repo-other/file");
        let link = root.join("home/file");
        fs::create_dir_all(outside.parent().unwrap()).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::create_dir_all(&repo).unwrap();
        fs::write(&outside, "outside").unwrap();

        FileSystem::create_relative_symlink(&outside, &link).unwrap();

        let err = FileSystem::validate_symlink_for_remove(&link, &repo).unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::FileSystem);
        assert_eq!(
            err.suggestion(),
            Some("use 'lnk add' to manage this file first")
        );
    }

    #[test]
    fn backup_rename_uses_lnk_backup_suffix() {
        let root = TestDir::new("lnk-fs");
        let path = root.join(".bashrc");
        fs::write(&path, "old").unwrap();

        let backup = FileSystem::backup_rename(&path).unwrap();

        assert_eq!(backup, root.join(".bashrc.lnk-backup"));
        assert!(!path.exists());
        assert_eq!(fs::read_to_string(backup).unwrap(), "old");
    }

    #[test]
    fn backup_rename_refuses_to_overwrite_existing_backup() {
        let root = TestDir::new("lnk-fs");
        let path = root.join(".bashrc");
        let backup = root.join(".bashrc.lnk-backup");
        fs::write(&path, "new").unwrap();
        fs::write(&backup, "old backup").unwrap();

        let err = FileSystem::backup_rename(&path).unwrap_err();

        assert_eq!(err.message(), "backup path already exists");
        assert_eq!(err.path(), Some(&backup));
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "old backup");
    }

    #[test]
    fn move_path_creates_destination_parent_and_moves_directory() {
        let root = TestDir::new("lnk-fs");
        let src = root.join("src");
        let dst = root.join("nested/dst");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("config"), "value").unwrap();

        FileSystem::move_path(&src, &dst).unwrap();

        assert!(!src.exists());
        assert_eq!(fs::read_to_string(dst.join("config")).unwrap(), "value");
    }
}
