use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};

use crate::{
    error::{LnkError, Result},
    git::Git,
    paths::RepoPath,
};

const BOOTSTRAP_SCRIPT: &str = "bootstrap.sh";

/// Where the script's stdout and stderr go. Its stdin is always inherited.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ScriptOutput {
    Inherit,
    Discard,
}

impl ScriptOutput {
    fn stdio(self) -> Stdio {
        match self {
            Self::Inherit => Stdio::inherit(),
            Self::Discard => Stdio::null(),
        }
    }
}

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

        Ok(self
            .is_script_file(BOOTSTRAP_SCRIPT)?
            .then(|| BOOTSTRAP_SCRIPT.to_owned()))
    }

    /// Runs the script through `bash`, so its file mode never needs to change.
    pub fn run_script(&self, script_name: &str, output: ScriptOutput) -> Result<()> {
        if script_name != BOOTSTRAP_SCRIPT || !self.is_script_file(script_name)? {
            return Err(LnkError::bootstrap_not_found(script_name));
        }

        let status = Command::new("bash")
            .arg(script_name)
            .current_dir(self.repo_path.as_path())
            .stdout(output.stdio())
            .stderr(output.stdio())
            .stdin(Stdio::inherit())
            .status()
            .map_err(LnkError::bootstrap_failed)?;

        if status.success() {
            Ok(())
        } else {
            Err(LnkError::bootstrap_failed(status))
        }
    }

    fn is_script_file(&self, script_name: &str) -> Result<bool> {
        let path = self.script_path(script_name);
        match fs::metadata(&path) {
            Ok(metadata) => Ok(metadata.is_file()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(LnkError::filesystem(format!(
                "failed to read bootstrap script: {err}"
            ))
            .with_path(path)),
        }
    }

    fn script_path(&self, script_name: &str) -> PathBuf {
        self.repo_path.as_path().join(script_name)
    }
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

        fs::remove_file(repo.as_path().join("bootstrap.sh")).unwrap();
        fs::create_dir(repo.as_path().join("bootstrap.sh")).unwrap();
        assert_eq!(runner.find_script().unwrap(), None);
    }
}
