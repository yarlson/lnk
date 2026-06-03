use std::{
    fmt,
    path::{Component, Path, PathBuf},
    process::Command,
};

use crate::error::{LnkError, Result};

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct RepoPath(PathBuf);

impl RepoPath {
    pub fn resolve(input: RepoPathInput) -> Self {
        if let Some(path) = input.lnk_home {
            return Self(path);
        }

        if let Some(path) = input.xdg_config_home {
            return Self(path.join("lnk"));
        }

        if let Some(home) = input.home_dir {
            return Self(home.join(".config").join("lnk"));
        }

        Self(PathBuf::from(".").join("lnk"))
    }

    pub fn from_env() -> Self {
        Self::resolve(RepoPathInput::from_env())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl fmt::Display for RepoPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct RepoPathInput {
    pub lnk_home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub home_dir: Option<PathBuf>,
}

impl RepoPathInput {
    pub fn from_env() -> Self {
        Self {
            lnk_home: env_path("LNK_HOME"),
            xdg_config_home: env_path("XDG_CONFIG_HOME"),
            home_dir: home_dir_from_env(),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum HostScope {
    Common,
    Host(HostName),
}

impl HostScope {
    pub fn storage_path(&self, repo_path: &RepoPath) -> PathBuf {
        match self {
            Self::Common => repo_path.as_path().to_path_buf(),
            Self::Host(host) => repo_path.as_path().join(format!("{}.lnk", host.as_str())),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct HostName(String);

impl HostName {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        let value = value.into();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(LnkError::environment("hostname is empty"));
        }
        if trimmed.contains('/') || trimmed.contains('\\') {
            return Err(LnkError::environment(
                "hostname must not contain path separators",
            ));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn current() -> Result<Self> {
        let output = Command::new("hostname")
            .output()
            .map_err(|err| LnkError::environment(format!("failed to get hostname: {err}")))?;
        if !output.status.success() {
            return Err(LnkError::environment("failed to get hostname"));
        }

        let hostname = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Self::new(hostname)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct DisplayPath(String);

impl DisplayPath {
    pub fn new(path: impl AsRef<Path>, home_dir: Option<&Path>) -> Self {
        let path = path.as_ref();
        if let Some(home_dir) = home_dir
            && let Ok(relative) = path.strip_prefix(home_dir)
        {
            if relative.as_os_str().is_empty() {
                return Self("~".to_owned());
            }
            return Self(format!("~/{}", relative.display()));
        }
        Self(path.display().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DisplayPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ManagedPathContext {
    pub repo_path: RepoPath,
    pub host_scope: HostScope,
    pub home_dir: PathBuf,
    pub current_dir: PathBuf,
}

impl ManagedPathContext {
    pub fn storage_path_for(&self, original_path: impl AsRef<Path>) -> PathBuf {
        let absolute = self.absolute_path(original_path.as_ref());
        self.host_scope
            .storage_path(&self.repo_path)
            .join(relative_from_home(&absolute, &self.home_dir))
    }

    pub fn display_storage_path_for(&self, original_path: impl AsRef<Path>) -> DisplayPath {
        DisplayPath::new(self.storage_path_for(original_path), Some(&self.home_dir))
    }

    pub fn relative_path_for(&self, original_path: impl AsRef<Path>) -> PathBuf {
        let absolute = self.absolute_path(original_path.as_ref());
        relative_from_home(&absolute, &self.home_dir)
    }

    fn absolute_path(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.current_dir.join(path)
        }
    }
}

pub fn display_source_path(path: impl AsRef<Path>, home_dir: Option<&Path>) -> DisplayPath {
    DisplayPath::new(path, home_dir)
}

fn relative_from_home(path: &Path, home_dir: &Path) -> PathBuf {
    path.strip_prefix(home_dir)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| rootless_path(path))
}

fn rootless_path(path: &Path) -> PathBuf {
    path.components()
        .filter_map(|component| match component {
            Component::Prefix(prefix) => Some(PathBuf::from(prefix.as_os_str())),
            Component::Normal(value) => Some(PathBuf::from(value)),
            _ => None,
        })
        .collect()
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home_dir_from_env() -> Option<PathBuf> {
    env_path("HOME").or_else(|| env_path("USERPROFILE"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{DisplayPath, HostName, HostScope, ManagedPathContext, RepoPath, RepoPathInput};

    fn repo_input() -> RepoPathInput {
        RepoPathInput {
            lnk_home: None,
            xdg_config_home: None,
            home_dir: Some(PathBuf::from("/home/alice")),
        }
    }

    #[test]
    fn repo_path_precedence_uses_lnk_home_first() {
        let mut input = repo_input();
        input.lnk_home = Some(PathBuf::from("/custom/lnk"));
        input.xdg_config_home = Some(PathBuf::from("/xdg"));

        assert_eq!(
            RepoPath::resolve(input).as_path(),
            PathBuf::from("/custom/lnk")
        );
    }

    #[test]
    fn repo_path_precedence_uses_xdg_before_home() {
        let mut input = repo_input();
        input.xdg_config_home = Some(PathBuf::from("/xdg"));

        assert_eq!(
            RepoPath::resolve(input).as_path(),
            PathBuf::from("/xdg/lnk")
        );
    }

    #[test]
    fn repo_path_falls_back_to_home_config() {
        assert_eq!(
            RepoPath::resolve(repo_input()).as_path(),
            PathBuf::from("/home/alice/.config/lnk")
        );
    }

    #[test]
    fn repo_path_falls_back_to_relative_lnk_when_home_unavailable() {
        let input = RepoPathInput {
            lnk_home: None,
            xdg_config_home: None,
            home_dir: None,
        };

        assert_eq!(RepoPath::resolve(input).as_path(), PathBuf::from("./lnk"));
    }

    #[test]
    fn host_storage_path_uses_host_directory() {
        let repo = RepoPath(PathBuf::from("/repo"));
        let host = HostScope::Host(HostName::new("work").unwrap());

        assert_eq!(host.storage_path(&repo), PathBuf::from("/repo/work.lnk"));
    }

    #[test]
    fn hostname_lookup_returns_non_empty_host() {
        let host = HostName::current().unwrap();

        assert!(!host.as_str().is_empty());
    }

    #[test]
    fn hostname_rejects_empty_host() {
        assert!(HostName::new("   ").is_err());
    }

    #[test]
    fn hostname_rejects_path_separators() {
        assert!(HostName::new("../work").is_err());
        assert!(HostName::new("team\\work").is_err());
    }

    #[test]
    fn common_storage_path_is_repo_root() {
        let repo = RepoPath(PathBuf::from("/repo"));

        assert_eq!(
            HostScope::Common.storage_path(&repo),
            PathBuf::from("/repo")
        );
    }

    #[test]
    fn display_path_replaces_home_with_tilde() {
        let display = DisplayPath::new(
            "/home/alice/.config/lnk/.vimrc",
            Some("/home/alice".as_ref()),
        );

        assert_eq!(display.as_str(), "~/.config/lnk/.vimrc");
    }

    #[test]
    fn managed_path_formatting_uses_common_storage() {
        let context = ManagedPathContext {
            repo_path: RepoPath(PathBuf::from("/home/alice/.config/lnk")),
            host_scope: HostScope::Common,
            home_dir: PathBuf::from("/home/alice"),
            current_dir: PathBuf::from("/home/alice"),
        };

        assert_eq!(
            context
                .display_storage_path_for("/home/alice/.vimrc")
                .as_str(),
            "~/.config/lnk/.vimrc"
        );
    }

    #[test]
    fn managed_path_formatting_uses_host_storage() {
        let context = ManagedPathContext {
            repo_path: RepoPath(PathBuf::from("/home/alice/.config/lnk")),
            host_scope: HostScope::Host(HostName::new("work").unwrap()),
            home_dir: PathBuf::from("/home/alice"),
            current_dir: PathBuf::from("/home/alice"),
        };

        assert_eq!(
            context
                .display_storage_path_for("/home/alice/.ssh/config")
                .as_str(),
            "~/.config/lnk/work.lnk/.ssh/config"
        );
    }

    #[test]
    fn managed_path_formatting_strips_root_for_paths_outside_home() {
        let context = ManagedPathContext {
            repo_path: RepoPath(PathBuf::from("/home/alice/.config/lnk")),
            host_scope: HostScope::Common,
            home_dir: PathBuf::from("/home/alice"),
            current_dir: PathBuf::from("/tmp"),
        };

        assert_eq!(
            context.storage_path_for("/opt/app/config"),
            PathBuf::from("/home/alice/.config/lnk/opt/app/config")
        );
    }
}
