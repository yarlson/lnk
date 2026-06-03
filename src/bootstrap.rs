use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{
    error::{LnkError, Result},
    git::Git,
    paths::RepoPath,
};

const BOOTSTRAP_SCRIPT: &str = "bootstrap.sh";

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct BootstrapRunner {
    repo_path: RepoPath,
    git: Git,
}

impl BootstrapRunner {
    pub fn new(repo_path: RepoPath) -> Self {
        let git = Git::new(repo_path.as_path());
        Self { repo_path, git }
    }

    pub fn find_script(&self) -> Result<Option<String>> {
        if !self.git.is_git_repository() {
            return Err(LnkError::not_initialized());
        }

        let script_path = self.script_path(BOOTSTRAP_SCRIPT);
        if script_path.exists() {
            return Ok(Some(BOOTSTRAP_SCRIPT.to_owned()));
        }

        Ok(None)
    }

    pub fn run_script_inherited(&self, script_name: &str) -> Result<()> {
        self.run_script(
            script_name,
            Stdio::inherit(),
            Stdio::inherit(),
            Stdio::inherit(),
        )
    }

    fn run_script(
        &self,
        script_name: &str,
        stdout: Stdio,
        stderr: Stdio,
        stdin: Stdio,
    ) -> Result<()> {
        if script_name != BOOTSTRAP_SCRIPT {
            return Err(LnkError::bootstrap_not_found(script_name));
        }

        let script_path = self.script_path(script_name);
        if !script_path.exists() {
            return Err(LnkError::bootstrap_not_found(script_name));
        }

        make_executable(&script_path)?;

        let status = Command::new("bash")
            .arg(script_name)
            .current_dir(self.repo_path.as_path())
            .stdout(stdout)
            .stderr(stderr)
            .stdin(stdin)
            .status()
            .map_err(LnkError::bootstrap_failed)?;

        if status.success() {
            Ok(())
        } else {
            Err(LnkError::bootstrap_failed(status))
        }
    }

    fn script_path(&self, script_name: &str) -> PathBuf {
        self.repo_path.as_path().join(script_name)
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let permissions = fs::Permissions::from_mode(0o755);
    fs::set_permissions(path, permissions).map_err(|err| LnkError::bootstrap_perms(path, err))
}

#[cfg(not(unix))]
fn make_executable(path: &Path) -> Result<()> {
    let mut permissions = fs::metadata(path)
        .map_err(|err| LnkError::bootstrap_perms(path, err))?
        .permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).map_err(|err| LnkError::bootstrap_perms(path, err))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::BootstrapRunner;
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
    fn find_script_requires_initialized_repo() {
        let dir = TestDir::new("lnk-bootstrap");
        let runner = BootstrapRunner::new(repo_path(&dir));

        let err = runner.find_script().unwrap_err();

        assert_eq!(err.kind(), &ErrorKind::NotInitialized);
        assert_eq!(err.suggestion(), Some("run 'lnk init' first"));
    }

    #[test]
    fn find_script_only_discovers_repo_root_bootstrap() {
        let dir = TestDir::new("lnk-bootstrap");
        let repo = repo_path(&dir);
        fs::create_dir_all(repo.as_path()).unwrap();
        Git::new(repo.as_path()).init().unwrap();
        fs::write(repo.as_path().join("bootstrap.local.sh"), "echo no").unwrap();

        let runner = BootstrapRunner::new(repo.clone());
        assert_eq!(runner.find_script().unwrap(), None);

        fs::write(repo.as_path().join("bootstrap.sh"), "echo yes").unwrap();

        assert_eq!(
            runner.find_script().unwrap(),
            Some("bootstrap.sh".to_owned())
        );
    }
}
