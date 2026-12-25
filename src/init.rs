use std::{fs, path::PathBuf};

use crate::{
    error::{LnkError, Result},
    git::Git,
    paths::RepoPath,
    tracker,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct InitService {
    repo_path: RepoPath,
    git: Git,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct InitOptions<'a> {
    pub remote_url: Option<&'a str>,
    pub force: bool,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum InitOutcome {
    Local {
        adopted_existing: bool,
    },
    Remote {
        host_configs: Vec<String>,
        leftover_backup: Option<PathBuf>,
    },
}

impl InitService {
    pub fn new(repo_path: RepoPath) -> Self {
        let git = Git::new(repo_path.as_path());
        Self { repo_path, git }
    }

    pub fn init(&self, options: InitOptions<'_>) -> Result<InitOutcome> {
        match options.remote_url {
            Some(remote_url) if remote_url.trim().is_empty() => {
                Err(LnkError::environment("remote URL is empty"))
            }
            Some(remote_url) => self.clone_remote(remote_url, options.force),
            None => self.init_local(),
        }
    }

    /// Whether cloning would replace something: a file, a symlink or a
    /// directory with any entry. An unreadable path is an error, not "empty".
    pub fn has_existing_content(&self) -> Result<bool> {
        let path = self.repo_path.as_path();
        let failed = |err: std::io::Error| {
            LnkError::filesystem(format!("failed to inspect lnk directory: {err}")).with_path(path)
        };
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() => fs::read_dir(path)
                .map_err(failed)?
                .next()
                .transpose()
                .map(|entry| entry.is_some())
                .map_err(failed),
            Ok(_) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(failed(err)),
        }
    }

    fn init_local(&self) -> Result<InitOutcome> {
        fs::create_dir_all(self.repo_path.as_path()).map_err(|err| {
            LnkError::filesystem(format!("failed to create lnk directory: {err}"))
                .with_path(self.repo_path.as_path())
        })?;

        if self.git.is_git_repository() {
            if self.git.is_lnk_repository()? {
                return Ok(InitOutcome::Local {
                    adopted_existing: true,
                });
            }
            return Err(LnkError::git_repo_exists(self.repo_path.as_path()));
        }

        self.git.init()?;

        Ok(InitOutcome::Local {
            adopted_existing: false,
        })
    }

    fn clone_remote(&self, remote_url: &str, force: bool) -> Result<InitOutcome> {
        let path = self.repo_path.as_path();
        if !force && self.has_existing_content()? {
            // Only the message differs: both outcomes refuse.
            return Err(if tracker::has_index_file(path).unwrap_or(false) {
                LnkError::managed_files_exist(path)
            } else {
                LnkError::repo_not_empty(path)
            });
        }

        let outcome = self.git.clone_repo(remote_url)?;

        Ok(InitOutcome::Remote {
            // The clone succeeded; host names only feed the next-step hints.
            host_configs: tracker::host_configs(path).unwrap_or_default(),
            leftover_backup: outcome.leftover_backup,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{InitOptions, InitOutcome, InitService};
    use crate::{
        error::ErrorKind,
        git::Git,
        paths::{RepoPath, RepoPathInput},
        test_support::TestDir,
    };

    fn repo_path(dir: &TestDir) -> RepoPath {
        RepoPath::resolve(RepoPathInput {
            lnk_home: Some(dir.path().to_path_buf()),
            xdg_config_home: None,
            home_dir: None,
        })
    }

    #[test]
    fn local_init_creates_git_repo() {
        let dir = TestDir::new("lnk-init");
        let service = InitService::new(repo_path(&dir));

        let outcome = service
            .init(InitOptions {
                remote_url: None,
                force: false,
            })
            .unwrap();

        assert_eq!(
            outcome,
            InitOutcome::Local {
                adopted_existing: false
            }
        );
        assert!(dir.join(".git").exists());
    }

    #[test]
    fn local_init_adopts_empty_lnk_repo() {
        let dir = TestDir::new("lnk-init");
        Git::new(dir.path()).init().unwrap();
        let service = InitService::new(repo_path(&dir));

        let outcome = service
            .init(InitOptions {
                remote_url: None,
                force: false,
            })
            .unwrap();

        assert_eq!(
            outcome,
            InitOutcome::Local {
                adopted_existing: true
            }
        );
    }

    #[test]
    fn clone_refuses_existing_managed_content_without_force() {
        let dir = TestDir::new("lnk-init");
        fs::write(dir.join(".lnk.work"), ".zshrc\n").unwrap();
        let service = InitService::new(repo_path(&dir));

        let err = service
            .init(InitOptions {
                remote_url: Some("/tmp/remote"),
                force: false,
            })
            .unwrap_err();

        assert_eq!(err.kind(), &ErrorKind::ManagedFilesExist);
        assert_eq!(
            err.suggestion(),
            Some("use 'lnk pull' to update from remote instead of 'lnk init -r'")
        );
    }
}
