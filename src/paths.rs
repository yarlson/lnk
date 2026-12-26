use std::{
    fmt,
    path::{Component, Path, PathBuf},
};

use crate::{
    error::{LnkError, Result},
    fs::{
        canonicalize, identity, is_physically_inside, is_symlink, normalize_absolute,
        normalize_lexical, physical_location,
    },
    tracker::EDITOR_SWAP_SUFFIXES,
};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum RepoPathOrigin {
    Absolute,
    Relative,
}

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

    /// The configured repository path, made absolute against the current directory.
    pub fn from_env() -> Self {
        Self::resolve_with_origin(RepoPathInput::from_env(), None).0
    }

    pub(crate) fn resolve_with_origin(
        input: RepoPathInput,
        caller_dir: Option<&Path>,
    ) -> (Self, RepoPathOrigin) {
        let configured = Self::resolve(input);
        if configured.0.is_absolute() {
            return (
                Self(normalize_lexical(&configured.0)),
                RepoPathOrigin::Absolute,
            );
        }
        let resolved = match caller_dir {
            Some(dir) => normalize_lexical(&dir.join(&configured.0)),
            None => normalize_absolute(&configured.0),
        };
        let absolute = if resolved.is_absolute() {
            resolved
        } else {
            std::path::absolute(&configured.0)
                .map(|path| normalize_lexical(&path))
                .unwrap_or(resolved)
        };
        (Self(absolute), RepoPathOrigin::Relative)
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
            home_dir: home_dir_opt(),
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

    pub fn host(&self) -> Option<&HostName> {
        match self {
            Self::Common => None,
            Self::Host(host) => Some(host),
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
        if trimmed.contains(':') || value.contains(char::is_control) {
            return Err(LnkError::environment(
                "hostname must not contain ':' or control characters",
            ));
        }
        let index = format!(".lnk.{trimmed}");
        if EDITOR_SWAP_SUFFIXES
            .iter()
            .any(|suffix| index.ends_with(suffix))
        {
            return Err(LnkError::environment(
                "hostname must not end like an editor swap or backup file",
            ));
        }
        if !is_single_name(&index) || !is_single_name(&format!("{trimmed}.lnk")) {
            return Err(LnkError::environment("hostname is not a valid file name"));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_single_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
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
            let names = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>();
            return Self(format!("~/{}", names.join("/")));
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
    pub fn storage_path_for(&self, original_path: impl AsRef<Path>) -> Result<PathBuf> {
        Ok(self
            .host_scope
            .storage_path(&self.repo_path)
            .join(self.relative_path_for(original_path)?))
    }

    pub fn display_storage_path_for(&self, original_path: impl AsRef<Path>) -> Result<DisplayPath> {
        Ok(DisplayPath::new(
            self.storage_path_for(original_path)?,
            Some(&self.home_dir),
        ))
    }

    /// The path below the home directory; anything else cannot be managed.
    pub fn relative_path_for(&self, original_path: impl AsRef<Path>) -> Result<PathBuf> {
        let path = self.absolute_path(original_path)?;
        let relative = relative_from_home(&path, &self.home_dir)?;
        // A symlinked parent may lead out of the home directory despite the spelling.
        if !is_physically_inside(&path, &self.home_dir) {
            return Err(outside_home(&path));
        }
        Ok(relative)
    }

    /// The name below the home directory, even if a symlinked parent leads out of it.
    pub(crate) fn relative_name_for(&self, original_path: impl AsRef<Path>) -> Result<PathBuf> {
        relative_from_home(&self.absolute_path(original_path)?, &self.home_dir)
    }

    /// The path that the operating system would open for `path`. Names are kept
    /// as given, except that `..` after a symlink leaves the link's target.
    pub fn absolute_path(&self, path: impl AsRef<Path>) -> Result<PathBuf> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Err(LnkError::filesystem("path is empty"));
        }

        let mut absolute = PathBuf::new();
        let mut resolved = false;
        for component in self.current_dir.join(path).components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    if is_symlink(&absolute) {
                        absolute = canonicalize(&absolute).map_err(|err| {
                            LnkError::filesystem(format!("failed to resolve directory: {err}"))
                                .with_path(&absolute)
                        })?;
                        resolved = true;
                    }
                    absolute.pop();
                }
                Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                    absolute.push(component);
                }
            }
        }

        // Resolving a link may have replaced the configured spelling of the home directory.
        if resolved
            && let Ok(real_home) = canonicalize(&self.home_dir)
            && let Ok(inside) = absolute.strip_prefix(real_home)
        {
            return Ok(self.home_dir.join(inside));
        }
        Ok(absolute)
    }
}

pub fn display_source_path(path: impl AsRef<Path>, home_dir: Option<&Path>) -> DisplayPath {
    DisplayPath::new(path, home_dir)
}

pub fn home_dir() -> Result<PathBuf> {
    home_dir_opt().ok_or_else(|| LnkError::environment("home directory is unavailable"))
}

pub fn home_dir_opt() -> Option<PathBuf> {
    env_path("HOME")
        .or_else(|| env_path("USERPROFILE"))
        .or_else(home_drive_path)
}

/// The current directory as the shell names it: `$PWD` when it is the same
/// directory, so that a symlinked home still matches `$HOME`.
pub fn logical_current_dir() -> Result<PathBuf> {
    let physical = std::env::current_dir()
        .map_err(|err| LnkError::environment(format!("failed to get current directory: {err}")))?;
    let logical = env_path("PWD").filter(|pwd| {
        pwd.is_absolute()
            && !pwd.components().any(|part| part == Component::ParentDir)
            && matches!(
                (identity(pwd), identity(&physical)),
                (Ok(left), Ok(right)) if left == right
            )
    });
    Ok(logical.unwrap_or(physical))
}

fn outside_home(path: &Path) -> LnkError {
    LnkError::filesystem("lnk only manages files inside your home directory").with_path(path)
}

fn relative_from_home(path: &Path, home_dir: &Path) -> Result<PathBuf> {
    let home_dir = normalize_lexical(home_dir);
    let relative = match path.strip_prefix(&home_dir) {
        Ok(relative) => relative.to_path_buf(),
        // One side may name the home directory through a symlink.
        Err(_) => {
            let real_home = canonicalize(&home_dir).map_err(|_| outside_home(path))?;
            physical_location(path)
                .strip_prefix(&real_home)
                .map_err(|_| outside_home(path))?
                .to_path_buf()
        }
    };
    if relative.as_os_str().is_empty() {
        return Err(
            LnkError::filesystem("lnk cannot manage the home directory itself").with_path(path),
        );
    }
    Ok(relative)
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn home_drive_path() -> Option<PathBuf> {
    let mut home = env_path("HOMEDRIVE")?.into_os_string();
    home.push(env_path("HOMEPATH")?);
    Some(PathBuf::from(home))
}

#[cfg(not(windows))]
fn home_drive_path() -> Option<PathBuf> {
    None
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
    fn hostname_rejects_empty_host() {
        assert!(HostName::new("   ").is_err());
    }

    #[test]
    fn hostname_rejects_path_separators() {
        assert!(HostName::new("../work").is_err());
        assert!(HostName::new("team\\work").is_err());
    }

    #[test]
    fn hostname_rejects_names_that_cannot_name_an_index_and_a_directory() {
        for name in [
            "D:evil", "work~", "work.swp", "work.swo", "work.swn", "work.swx", "swp", "wo\0rk",
            "wo\nrk", "wo\rrk", "work\n", "wo\x1brk",
        ] {
            assert!(HostName::new(name).is_err(), "{name:?}");
        }
        for name in ["work", "my-mac.local", "WorkMac", "büro", "swpfile"] {
            assert_eq!(HostName::new(name).unwrap().as_str(), name);
        }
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
                .unwrap()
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
                .unwrap()
                .as_str(),
            "~/.config/lnk/work.lnk/.ssh/config"
        );
    }

    #[test]
    fn managed_paths_outside_home_are_rejected() {
        let context = ManagedPathContext {
            repo_path: RepoPath(PathBuf::from("/home/alice/.config/lnk")),
            host_scope: HostScope::Common,
            home_dir: PathBuf::from("/home/alice"),
            current_dir: PathBuf::from("/tmp"),
        };

        for path in ["/opt/app/config", "config", "/home/alice"] {
            assert!(context.relative_path_for(path).is_err(), "{path}");
        }
        assert_eq!(
            context.absolute_path("").unwrap_err().message(),
            "path is empty"
        );
    }

    #[test]
    fn managed_paths_are_normalized() {
        let context = ManagedPathContext {
            repo_path: RepoPath(PathBuf::from("/home/alice/.config/lnk")),
            host_scope: HostScope::Common,
            home_dir: PathBuf::from("/home/alice"),
            current_dir: PathBuf::from("/home/alice/project"),
        };

        assert_eq!(
            context.relative_path_for("./sub/../../.vimrc").unwrap(),
            PathBuf::from(".vimrc")
        );
    }
}
