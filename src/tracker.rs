use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use crate::{
    error::{LnkError, Result},
    fs::{canonicalize, confined_storage_path, discard, physical_location, unique_sibling},
    paths::{HostScope, RepoPath},
};

const COMMON_INDEX: &str = ".lnk";
const HOST_INDEX_PREFIX: &str = ".lnk.";
const HOST_STORAGE_SUFFIX: &str = ".lnk";
/// An index with one of these endings would be ignored as an editor's file.
pub(crate) const EDITOR_SWAP_SUFFIXES: [&str; 5] = [".swp", ".swo", ".swn", ".swx", "~"];

/// The exact bytes of an index file, or `None` when it did not exist.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct IndexSnapshot(Option<Vec<u8>>);

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Tracker {
    repo_path: RepoPath,
    host_scope: HostScope,
}

impl Tracker {
    pub fn new(repo_path: RepoPath, host_scope: HostScope) -> Self {
        Self {
            repo_path,
            host_scope,
        }
    }

    pub fn repo_path(&self) -> &Path {
        self.repo_path.as_path()
    }

    pub fn lnk_file_name(&self) -> String {
        match &self.host_scope {
            HostScope::Common => COMMON_INDEX.to_owned(),
            HostScope::Host(host) => format!("{HOST_INDEX_PREFIX}{}", host.as_str()),
        }
    }

    pub fn lnk_file_path(&self) -> PathBuf {
        self.repo_path.as_path().join(self.lnk_file_name())
    }

    pub fn host_storage_path(&self) -> PathBuf {
        self.host_scope.storage_path(&self.repo_path)
    }

    /// Where `relative` is stored. A path that leaves this scope's storage, by
    /// its spelling or through a symlink in the repository, is an error.
    pub(crate) fn confined_storage_path(&self, relative: &str) -> Result<PathBuf> {
        let root = self.host_storage_path();
        let path = confined_storage_path(self.repo_path(), &root, Path::new(relative))?;
        let real_root = canonicalize(&root).unwrap_or(root);
        let location = physical_location(&path);
        let inside = location.strip_prefix(real_root).unwrap_or(&location);
        if self.host_scope == HostScope::Common && is_layout_path(&inside.to_string_lossy()) {
            return Err(LnkError::filesystem("path belongs to the lnk repository").with_path(path));
        }
        Ok(path)
    }

    pub fn managed_items(&self) -> Result<Vec<String>> {
        read_index(&self.lnk_file_path())
    }

    pub(crate) fn snapshot(&self) -> Result<IndexSnapshot> {
        let path = self.lnk_file_path();
        read_bytes(&path).map(IndexSnapshot)
    }

    pub(crate) fn restore(&self, snapshot: &IndexSnapshot) -> Result<()> {
        let path = self.lnk_file_path();
        match &snapshot.0 {
            Some(content) => write_atomically(&path, content),
            None => match fs::remove_file(&path) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    Err(write_failed(&path, &err))
                }
                _ => Ok(()),
            },
        }
    }

    pub fn add_managed_item(&self, relative_path: impl AsRef<str>) -> Result<()> {
        let mut items = self.managed_items()?;
        items.push(relative_path.as_ref().to_owned());
        self.write_managed_items(items)
    }

    pub fn remove_managed_item(&self, relative_path: impl AsRef<str>) -> Result<()> {
        let relative_path = relative_path.as_ref();
        let items = self
            .managed_items()?
            .into_iter()
            .filter(|item| item != relative_path)
            .collect::<Vec<_>>();

        self.write_managed_items(items)
    }

    pub fn write_managed_items(&self, items: impl IntoIterator<Item = String>) -> Result<()> {
        let path = self.lnk_file_path();
        let items = items.into_iter().collect::<BTreeSet<_>>();
        let content = if items.is_empty() {
            String::new()
        } else {
            format!("{}\n", items.into_iter().collect::<Vec<_>>().join("\n"))
        };

        write_atomically(&path, content.as_bytes())
    }
}

/// Whether a path in common storage would hit git metadata, an index or host
/// storage. Compared without case for case-insensitive disks.
pub(crate) fn is_layout_path(relative: &str) -> bool {
    let root = relative
        .split(['/', std::path::MAIN_SEPARATOR])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    root == ".git" || root.starts_with(HOST_INDEX_PREFIX) || root.ends_with(HOST_STORAGE_SUFFIX)
}

/// Entries are kept byte for byte: a file name may start or end with a space.
pub(crate) fn read_index(path: &Path) -> Result<Vec<String>> {
    let Some(content) = read_bytes(path)? else {
        return Ok(Vec::new());
    };

    content
        .split(|byte| *byte == b'\n')
        .enumerate()
        .map(|(number, line)| (number, line.strip_suffix(b"\r").unwrap_or(line)))
        .filter(|(_, line)| !line.is_empty())
        .map(|(number, line)| {
            let entry = std::str::from_utf8(line).map_err(|_| {
                LnkError::filesystem(format!(
                    "failed to read .lnk file: line {} is not valid UTF-8",
                    number + 1
                ))
                .with_path(path)
            })?;
            Ok(portable_separators(entry))
        })
        .collect()
}

/// Every entry of the common index and of all host indexes.
pub(crate) fn all_managed_items(repo_path: &Path) -> Result<BTreeSet<String>> {
    let mut items = read_index(&repo_path.join(COMMON_INDEX))?
        .into_iter()
        .collect::<BTreeSet<_>>();
    for host in host_configs(repo_path)? {
        items.extend(read_index(
            &repo_path.join(format!("{HOST_INDEX_PREFIX}{host}")),
        )?);
    }
    Ok(items)
}

pub(crate) fn has_index_file(repo_path: &Path) -> Result<bool> {
    Ok(index_file_names(repo_path)?
        .iter()
        .any(|name| name == COMMON_INDEX || name.starts_with(HOST_INDEX_PREFIX)))
}

pub fn host_configs(repo_path: &Path) -> Result<Vec<String>> {
    let mut hosts = index_file_names(repo_path)?
        .iter()
        .filter_map(|name| name.strip_prefix(HOST_INDEX_PREFIX))
        .filter(|host| !host.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    hosts.sort();
    Ok(hosts)
}

/// Names of the regular files that can be indexes; editor swap files are not.
fn index_file_names(repo_path: &Path) -> Result<Vec<String>> {
    let failed = |err: std::io::Error| {
        LnkError::filesystem(format!("failed to read lnk directory: {err}")).with_path(repo_path)
    };
    let entries = match fs::read_dir(repo_path) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(failed(err)),
    };

    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with(COMMON_INDEX)
            && !EDITOR_SWAP_SUFFIXES
                .iter()
                .any(|suffix| name.ends_with(suffix))
            && entry.path().is_file()
        {
            names.push(name);
        }
    }
    Ok(names)
}

#[cfg(windows)]
fn portable_separators(entry: &str) -> String {
    entry.replace('\\', "/")
}

#[cfg(not(windows))]
fn portable_separators(entry: &str) -> String {
    entry.to_owned()
}

fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(content) => Ok(Some(content)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => {
            Err(LnkError::filesystem(format!("failed to read .lnk file: {err}")).with_path(path))
        }
    }
}

/// Replaces `path` in one rename, so a crash never leaves a truncated index.
fn write_atomically(path: &Path, content: &[u8]) -> Result<()> {
    // `.lnk-tmp` rather than `.lnk.` keeps the file from looking like a host index.
    let temporary = unique_sibling(&path.with_file_name("lnk-tmp"), "write");
    let result = fs::File::create_new(&temporary)
        .and_then(|mut file| {
            file.write_all(content)?;
            file.sync_all()?;
            match fs::metadata(path) {
                Ok(existing) => file.set_permissions(existing.permissions()),
                Err(_) => Ok(()),
            }
        })
        .and_then(|()| fs::rename(&temporary, path));
    result.map_err(|err| {
        // The write error is the one to report; a leftover temporary file is harmless.
        let _ = discard(&temporary);
        write_failed(path, &err)
    })
}

fn write_failed(path: &Path, err: &std::io::Error) -> LnkError {
    LnkError::filesystem(format!("failed to write .lnk file: {err}")).with_path(path)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::Tracker;
    use crate::{
        paths::{HostName, HostScope, RepoPath, RepoPathInput},
        test_support::TestDir,
    };

    fn repo_path(path: &Path) -> RepoPath {
        RepoPath::resolve(RepoPathInput {
            lnk_home: Some(path.to_path_buf()),
            xdg_config_home: None,
            home_dir: None,
        })
    }

    #[test]
    fn common_and_host_paths_are_owned_by_tracker() {
        let repo = TestDir::new("lnk-tracker");
        let common = Tracker::new(repo_path(repo.path()), HostScope::Common);
        let host = Tracker::new(
            repo_path(repo.path()),
            HostScope::Host(HostName::new("work").unwrap()),
        );

        assert_eq!(common.lnk_file_name(), ".lnk");
        assert_eq!(common.host_storage_path(), repo.path());
        assert_eq!(host.lnk_file_name(), ".lnk.work");
        assert_eq!(
            host.host_storage_path(),
            common.repo_path().join("work.lnk")
        );
    }

    #[test]
    fn missing_and_zero_byte_index_read_empty() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);

        assert_eq!(tracker.managed_items().unwrap(), Vec::<String>::new());

        fs::write(tracker.lnk_file_path(), "").unwrap();

        assert_eq!(tracker.managed_items().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn read_skips_blank_lines_and_keeps_spaces_in_names() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);
        fs::write(tracker.lnk_file_path(), ".bashrc\r\n\n spaced \r\n").unwrap();

        assert_eq!(
            tracker.managed_items().unwrap(),
            vec![".bashrc".to_owned(), " spaced ".to_owned()]
        );
    }

    #[test]
    fn non_utf8_entry_names_the_file_and_line() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);
        fs::write(tracker.lnk_file_path(), b".bashrc\n\xff\n").unwrap();

        let err = tracker.managed_items().unwrap_err();

        assert!(err.message().contains("line 2"));
        assert_eq!(err.path(), Some(&tracker.lnk_file_path()));
    }

    #[test]
    fn write_leaves_no_temporary_file_and_fails_without_damage() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);
        tracker.add_managed_item(".vimrc").unwrap();

        assert_eq!(fs::read_dir(repo.path()).unwrap().count(), 1);

        fs::remove_file(tracker.lnk_file_path()).unwrap();
        fs::create_dir(tracker.lnk_file_path()).unwrap();
        assert!(tracker.write_managed_items(vec![".a".to_owned()]).is_err());
        assert_eq!(fs::read_dir(repo.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_deletes_its_read_only_temporary_file() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);
        let index = tracker.lnk_file_path();
        // The temporary file takes over this read-only attribute, and cannot replace a directory.
        fs::create_dir(&index).unwrap();
        let writable = fs::metadata(&index).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&index, read_only).unwrap();

        let result = tracker.write_managed_items(vec![".a".to_owned()]);
        fs::set_permissions(&index, writable).unwrap();

        assert!(result.is_err());
        assert_eq!(fs::read_dir(repo.path()).unwrap().count(), 1);
    }

    #[test]
    fn host_configs_lists_index_files_only() {
        let repo = TestDir::new("lnk-tracker");
        for name in [".lnk.work", ".lnk", ".lnk.laptop", ".lnk.swp", ".lnk.work~"] {
            fs::write(repo.join(name), "").unwrap();
        }
        fs::create_dir(repo.join(".lnk.directory")).unwrap();

        assert_eq!(
            super::host_configs(repo.path()).unwrap(),
            vec!["laptop".to_owned(), "work".to_owned()]
        );
    }

    #[test]
    fn write_sorts_dedupes_and_empty_write_is_zero_bytes() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);

        tracker
            .write_managed_items(vec![
                ".vimrc".to_owned(),
                ".bashrc".to_owned(),
                ".vimrc".to_owned(),
            ])
            .unwrap();

        assert_eq!(
            fs::read_to_string(tracker.lnk_file_path()).unwrap(),
            ".bashrc\n.vimrc\n"
        );

        tracker.write_managed_items(Vec::<String>::new()).unwrap();

        assert_eq!(fs::metadata(tracker.lnk_file_path()).unwrap().len(), 0);
    }

    #[test]
    fn add_and_remove_are_idempotent() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);

        tracker.add_managed_item(".vimrc").unwrap();
        tracker.add_managed_item(".bashrc").unwrap();
        tracker.add_managed_item(".vimrc").unwrap();

        assert_eq!(
            tracker.managed_items().unwrap(),
            vec![".bashrc".to_owned(), ".vimrc".to_owned()]
        );

        tracker.remove_managed_item(".vimrc").unwrap();
        tracker.remove_managed_item(".missing").unwrap();

        assert_eq!(tracker.managed_items().unwrap(), vec![".bashrc".to_owned()]);
    }

    #[test]
    fn host_index_read_write_add_and_remove_use_host_file() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(
            repo_path(repo.path()),
            HostScope::Host(HostName::new("laptop").unwrap()),
        );

        tracker
            .write_managed_items(vec![".zshrc".to_owned(), ".config/git".to_owned()])
            .unwrap();
        tracker.add_managed_item(".vimrc").unwrap();
        tracker.add_managed_item(".zshrc").unwrap();
        tracker.remove_managed_item(".config/git").unwrap();

        assert_eq!(
            tracker.managed_items().unwrap(),
            vec![".vimrc".to_owned(), ".zshrc".to_owned()]
        );
        assert_eq!(
            fs::read_to_string(repo.join(".lnk.laptop")).unwrap(),
            ".vimrc\n.zshrc\n"
        );
        assert!(!repo.join(".lnk").exists());
    }
}
