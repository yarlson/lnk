use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    error::{LnkError, Result},
    paths::{HostScope, RepoPath},
};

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
            HostScope::Common => ".lnk".to_owned(),
            HostScope::Host(host) => format!(".lnk.{}", host.as_str()),
        }
    }

    pub fn lnk_file_path(&self) -> PathBuf {
        self.repo_path.as_path().join(self.lnk_file_name())
    }

    pub fn host_storage_path(&self) -> PathBuf {
        self.host_scope.storage_path(&self.repo_path)
    }

    pub fn managed_items(&self) -> Result<Vec<String>> {
        let path = self.lnk_file_path();
        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                return Err(
                    LnkError::filesystem(format!("failed to read .lnk file: {err}"))
                        .with_path(path),
                );
            }
        };

        if content.is_empty() {
            return Ok(Vec::new());
        }

        Ok(content
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect())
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

        fs::write(&path, content).map_err(|err| {
            LnkError::filesystem(format!("failed to write .lnk file: {err}")).with_path(path)
        })
    }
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
    fn read_tolerates_blank_lines_and_trims_entries() {
        let repo = TestDir::new("lnk-tracker");
        let tracker = Tracker::new(repo_path(repo.path()), HostScope::Common);
        fs::write(tracker.lnk_file_path(), ".bashrc\n\n .vimrc \n  \n").unwrap();

        assert_eq!(
            tracker.managed_items().unwrap(),
            vec![".bashrc".to_owned(), ".vimrc".to_owned()]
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
