use std::{fs, path::Path};

use crate::{
    error::{LnkError, Result},
    git::Git,
    paths::RepoPath,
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
    Local { adopted_existing: bool },
    Remote { host_configs: Vec<String> },
}

impl InitService {
    pub fn new(repo_path: RepoPath) -> Self {
        let git = Git::new(repo_path.as_path());
        Self { repo_path, git }
    }

    pub fn init(&self, options: InitOptions<'_>) -> Result<InitOutcome> {
        match options.remote_url {
            Some(remote_url) if !remote_url.is_empty() => {
                self.clone_remote(remote_url, options.force)
            }
            _ => self.init_local(),
        }
    }

    pub fn has_user_content(&self) -> bool {
        has_user_content(self.repo_path.as_path())
    }

    fn init_local(&self) -> Result<InitOutcome> {
        fs::create_dir_all(self.repo_path.as_path()).map_err(|err| {
            LnkError::filesystem(format!("failed to create lnk directory: {err}"))
                .with_path(self.repo_path.as_path())
        })?;

        if self.git.is_git_repository() {
            if self.git.is_lnk_repository() {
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
        if self.has_user_content() && !force {
            return Err(LnkError::managed_files_exist(self.repo_path.as_path()));
        }

        self.git.clone_repo(remote_url)?;

        Ok(InitOutcome::Remote {
            host_configs: self.host_configs().unwrap_or_default(),
        })
    }

    fn host_configs(&self) -> Result<Vec<String>> {
        host_configs(self.repo_path.as_path())
    }
}

pub fn host_configs(repo_path: &Path) -> Result<Vec<String>> {
    let entries = match fs::read_dir(repo_path) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(
                LnkError::filesystem(format!("failed to read lnk directory: {err}"))
                    .with_path(repo_path),
            );
        }
    };

    let mut hosts = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| {
            LnkError::filesystem(format!("failed to read lnk directory entry: {err}"))
                .with_path(repo_path)
        })?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(host) = name.strip_prefix(".lnk.")
            && !host.is_empty()
        {
            hosts.push(host.to_owned());
        }
    }
    hosts.sort();
    Ok(hosts)
}

fn has_user_content(repo_path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(repo_path) else {
        return false;
    };

    entries.filter_map(|entry| entry.ok()).any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name == ".lnk" || name.starts_with(".lnk.")
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{InitOptions, InitOutcome, InitService, host_configs};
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

    #[test]
    fn host_config_discovery_sorts_lnk_host_files() {
        let dir = TestDir::new("lnk-init");
        fs::write(dir.join(".lnk.work"), "").unwrap();
        fs::write(dir.join(".lnk"), "").unwrap();
        fs::write(dir.join(".lnk.laptop"), "").unwrap();

        assert_eq!(
            host_configs(dir.path()).unwrap(),
            vec!["laptop".to_owned(), "work".to_owned()]
        );
    }
}
