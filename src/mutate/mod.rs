//! Moving files into and out of the repository.

use std::path::{Path, PathBuf};

use crate::{
    error::{LnkError, Result},
    git::Git,
    paths::{HostScope, ManagedPathContext, RepoPath, home_dir, logical_current_dir},
    tracker::Tracker,
};

mod add;
mod remove;
mod validate;

const PROGRESS_THRESHOLD: usize = 10;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct MutationService {
    git: Git,
    repo_path: RepoPath,
    tracker: Tracker,
    host_scope: HostScope,
}

/// How `add` treats a directory argument.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum AddMode {
    /// The directory is one managed item.
    AsGiven,
    /// Every regular file below it is its own item.
    Recursive,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct AddInfo {
    pub files: Vec<PathBuf>,
    /// Old copies that a cross-filesystem move could not delete.
    pub leftovers: Vec<PathBuf>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct RemoveInfo {
    pub source: PathBuf,
    pub storage_path: PathBuf,
    pub leftover: Option<PathBuf>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ForceRemoveInfo {
    pub source: PathBuf,
    /// Something at the home path that is not this configuration's link.
    pub kept: Option<PathBuf>,
}

impl MutationService {
    pub fn new(repo_path: RepoPath, host_scope: HostScope) -> Self {
        Self {
            git: Git::new(repo_path.as_path()),
            tracker: Tracker::new(repo_path.clone(), host_scope.clone()),
            repo_path,
            host_scope,
        }
    }

    fn ensure_initialized(&self) -> Result<()> {
        if self.git.is_git_repository() {
            Ok(())
        } else {
            Err(LnkError::not_initialized())
        }
    }

    fn path_context(&self) -> Result<ManagedPathContext> {
        Ok(ManagedPathContext {
            repo_path: self.repo_path.clone(),
            host_scope: self.host_scope.clone(),
            home_dir: home_dir()?,
            current_dir: logical_current_dir()?,
        })
    }

    fn git_path(&self, relative_path: &str) -> String {
        match &self.host_scope {
            HostScope::Common => relative_path.to_owned(),
            HostScope::Host(host) => format!("{}.lnk/{relative_path}", host.as_str()),
        }
    }
}

/// The index and git form of a relative path: UTF-8 with `/` separators.
fn relative_string(path: &Path) -> Result<String> {
    let names = path
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| LnkError::filesystem("managed path is not valid UTF-8").with_path(path))?;
    Ok(names.join("/"))
}

fn basename(relative_path: &str) -> &str {
    Path::new(relative_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(relative_path)
}

#[cfg(test)]
mod tests {
    use super::{AddMode, MutationService};
    use crate::{
        git::Git,
        paths::{HostScope, RepoPath, RepoPathInput},
        test_support::TestDir,
    };

    #[test]
    fn empty_paths_are_rejected_by_every_operation() {
        let dir = TestDir::new("lnk-mutate");
        Git::new(dir.path()).init().unwrap();
        let repo_path = RepoPath::resolve(RepoPathInput {
            lnk_home: Some(dir.path().to_path_buf()),
            xdg_config_home: None,
            home_dir: None,
        });
        let service = MutationService::new(repo_path, HostScope::Common);
        let empty = [String::new()];

        for err in [
            service.preview_add(&empty, AddMode::AsGiven).unwrap_err(),
            service.add(&empty, AddMode::Recursive, None).unwrap_err(),
            service.remove("").unwrap_err(),
            service.remove_force("").unwrap_err(),
        ] {
            assert_eq!(err.message(), "path is empty");
        }
    }
}
