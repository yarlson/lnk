//! Path arithmetic: lexical normalization, physical resolution and containment.

use std::{
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
};

use crate::{
    error::{LnkError, Result},
    paths::logical_current_dir,
};

/// The limit that Linux applies before it reports a symlink loop.
const MAX_FOLLOWED_LINKS: usize = 40;

/// Identifies one file however its path is spelled.
#[cfg(unix)]
#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct FileIdentity(u64, u64);

#[cfg(not(unix))]
#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct FileIdentity(String);

#[cfg(unix)]
pub(crate) fn identity(path: &Path) -> io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path)?;
    Ok(FileIdentity(metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
pub(crate) fn identity(path: &Path) -> io::Result<FileIdentity> {
    Ok(FileIdentity(
        canonicalize(path)?.to_string_lossy().to_lowercase(),
    ))
}

pub(crate) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path).map(simplify)
}

#[cfg(not(windows))]
fn simplify(path: PathBuf) -> PathBuf {
    path
}

/// Drops the `\\?\` prefix so that canonical and plain paths stay comparable.
#[cfg(windows)]
fn simplify(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// Resolves symlinks in the parents of `path`, but not `path` itself.
pub(crate) fn physical_location(path: &Path) -> PathBuf {
    let path = normalize_absolute(path);
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return path;
    };
    for ancestor in parent.ancestors() {
        if let Ok(real) = canonicalize(ancestor) {
            let missing = parent.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return real.join(missing).join(name);
        }
    }
    path
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum RepoRelation {
    /// The path is the repository or lies inside it.
    Inside,
    /// The path is a directory that holds the repository.
    Contains,
    Separate,
}

/// Relates `path` to the repository by spelling, resolved parents and file identity.
pub(crate) fn repo_relation(path: &Path, repo: &Path) -> RepoRelation {
    let path = normalize_absolute(path);
    let repo = normalize_absolute(repo);
    let location = physical_location(&path);
    let real_repo = canonicalize(&repo).unwrap_or_else(|_| repo.clone());
    let repo_id = identity(&repo).ok();
    let path_id = identity(&path).ok();
    let same = |candidate: &Path, id: &Option<FileIdentity>| {
        id.is_some() && identity(candidate).ok() == *id
    };

    if path.starts_with(&repo)
        || location.starts_with(&real_repo)
        || same(&path, &repo_id)
        || location.ancestors().skip(1).any(|dir| same(dir, &repo_id))
    {
        RepoRelation::Inside
    } else if repo.starts_with(&path)
        || real_repo.starts_with(&location)
        || real_repo.ancestors().any(|dir| same(dir, &path_id))
    {
        RepoRelation::Contains
    } else {
        RepoRelation::Separate
    }
}

/// Whether `path` lies inside `dir` once the symlinks in its parents are resolved.
pub(crate) fn is_physically_inside(path: &Path, dir: &Path) -> bool {
    let location = physical_location(path);
    let real_dir = canonicalize(dir).unwrap_or_else(|_| physical_location(dir));
    if location.starts_with(&real_dir) {
        return true;
    }
    // Identity catches other spellings, as on a case-insensitive filesystem.
    identity(&real_dir).is_ok_and(|dir_id| {
        location
            .ancestors()
            .skip(1)
            .any(|ancestor| identity(ancestor).is_ok_and(|id| id == dir_id))
    })
}

/// Whether lnk may create or replace something at `link_path`: it must stay in
/// `home`, and must not touch `repo` or be reached through a link stored there.
pub(crate) fn is_safe_link_path(link_path: &Path, home: &Path, repo: &Path) -> bool {
    repo_relation(link_path, repo) == RepoRelation::Separate
        && is_physically_inside(link_path, home)
        && !link_path
            .parent()
            .is_some_and(|parent| follows_link_in(parent, repo))
}

/// Resolves `path` one component at a time, because the resolved location no
/// longer shows that a link inside `repo` was on the way.
fn follows_link_in(path: &Path, repo: &Path) -> bool {
    let steps = |path: &Path| {
        path.components()
            .rev()
            .map(|component| component.as_os_str().to_os_string())
            .collect::<Vec<_>>()
    };
    let mut pending = steps(path);
    let mut current = PathBuf::new();
    let mut followed = 0;
    while let Some(step) = pending.pop() {
        if step == "." {
            continue;
        }
        if step == ".." {
            current.pop();
            continue;
        }
        current.push(step);
        let Ok(target) = fs::read_link(&current) else {
            continue;
        };
        followed += 1;
        if followed > MAX_FOLLOWED_LINKS || is_physically_inside(&current, repo) {
            return true;
        }
        current.pop();
        pending.extend(steps(&simplify(target)));
    }
    false
}

/// `relative_path` below `storage_root`, refused when a symlink between
/// `boundary` and the item could lead somewhere else.
pub(crate) fn confined_storage_path(
    boundary: &Path,
    storage_root: &Path,
    relative_path: &Path,
) -> Result<PathBuf> {
    let path = storage_path_for_relative(storage_root, relative_path)?;
    let through_symlink = path
        .ancestors()
        .skip(1)
        .take_while(|dir| *dir != boundary)
        .any(is_symlink);
    if through_symlink || !is_physically_inside(&path, storage_root) {
        return Err(path_escape(relative_path));
    }
    Ok(path)
}

pub(crate) fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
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
    let mut names = 0;
    for component in relative_path.components() {
        match component {
            Component::Normal(value) => {
                out.push(value);
                names += 1;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(path_escape(relative_path));
            }
        }
    }
    if names == 0 {
        return Err(path_escape(relative_path));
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
        logical_current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    normalize_lexical(&absolute)
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                out.push(component.as_os_str());
            }
        }
    }
    out
}

/// `None` when no relative path exists, as between two Windows drives.
fn diff_paths(from: &Path, target: &Path) -> Option<PathBuf> {
    if prefix_of(from) != prefix_of(target) {
        return None;
    }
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

fn prefix_of(path: &Path) -> Option<Component<'_>> {
    path.components()
        .next()
        .filter(|component| matches!(component, Component::Prefix(_)))
}

fn normal_components(path: &Path) -> Option<Vec<OsString>> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
            Component::Normal(value) => parts.push(value.to_os_string()),
            Component::ParentDir => return None,
        }
    }
    Some(parts)
}

fn path_escape(path: &Path) -> LnkError {
    LnkError::filesystem("managed path escapes storage root")
        .with_path(path)
        .with_suggestion("use a path inside the managed storage root")
}

#[cfg(all(test, windows))]
mod windows_tests {
    use std::path::Path;

    #[test]
    fn different_drives_have_no_relative_path() {
        assert!(super::diff_paths(Path::new(r"C:\a"), Path::new(r"D:\b")).is_none());
    }
}
