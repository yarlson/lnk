use std::{error, fmt, path::PathBuf};

pub type Result<T> = std::result::Result<T, LnkError>;

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum ErrorKind {
    AlreadyManaged,
    BootstrapFailed,
    BootstrapNotFound,
    FileSystem,
    Git,
    GitRepoExists,
    GitTimeout,
    InvalidColor,
    ManagedFilesExist,
    NoRemote,
    NotInitialized,
    RepoNotEmpty,
    NotImplemented,
    NotManaged,
    Environment,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LnkError {
    kind: ErrorKind,
    message: String,
    path: Option<PathBuf>,
    suggestion: Option<String>,
}

impl LnkError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            path: None,
            suggestion: None,
        }
    }

    pub fn invalid_color(value: impl Into<String>) -> Self {
        let value = value.into();
        Self::new(
            ErrorKind::InvalidColor,
            format!("invalid color mode: {value}"),
        )
        .with_suggestion("use auto, always, or never")
    }

    pub fn not_implemented(command: impl Into<String>) -> Self {
        Self::new(
            ErrorKind::NotImplemented,
            format!("unknown command: {}", command.into()),
        )
    }

    pub fn environment(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Environment, message)
    }

    pub fn filesystem(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::FileSystem, message)
    }

    pub fn git(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Git, message)
    }

    pub fn git_timeout() -> Self {
        Self::new(ErrorKind::GitTimeout, "git operation timed out")
    }

    pub fn managed_files_exist(path: impl Into<PathBuf>) -> Self {
        Self::new(
            ErrorKind::ManagedFilesExist,
            "directory already contains managed files",
        )
        .with_path(path)
        .with_suggestion("use 'lnk pull' to update from remote instead of 'lnk init -r'")
    }

    pub fn repo_not_empty(path: impl Into<PathBuf>) -> Self {
        Self::new(
            ErrorKind::RepoNotEmpty,
            "lnk directory already exists and is not empty",
        )
        .with_path(path)
        .with_suggestion("move it away, or re-run with --force to replace it")
    }

    pub fn git_repo_exists(path: impl Into<PathBuf>) -> Self {
        Self::new(
            ErrorKind::GitRepoExists,
            "directory contains an existing Git repository",
        )
        .with_path(path)
        .with_suggestion("backup or move the existing repository before initializing lnk")
    }

    pub fn not_initialized() -> Self {
        Self::new(ErrorKind::NotInitialized, "lnk repository not initialized")
            .with_suggestion("run 'lnk init' first")
    }

    pub fn already_managed(path: impl Into<PathBuf>) -> Self {
        Self::new(ErrorKind::AlreadyManaged, "file is already managed by lnk").with_path(path)
    }

    pub fn not_managed(path: impl Into<PathBuf>) -> Self {
        Self::new(ErrorKind::NotManaged, "file is not managed by lnk")
            .with_path(path)
            .with_suggestion("use 'lnk add' to manage this file first")
    }

    pub fn bootstrap_not_found(path: impl Into<PathBuf>) -> Self {
        Self::new(ErrorKind::BootstrapNotFound, "bootstrap script not found").with_path(path)
    }

    pub fn bootstrap_failed(err: impl fmt::Display) -> Self {
        Self::new(
            ErrorKind::BootstrapFailed,
            "bootstrap script failed with error",
        )
        .with_suggestion(err.to_string())
    }

    pub fn no_remote() -> Self {
        Self::new(ErrorKind::NoRemote, "no remote repository is configured")
            .with_suggestion("add a remote repository first")
    }

    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    /// Appends a further fact without replacing the existing suggestion.
    pub(crate) fn add_note(mut self, note: impl Into<String>) -> Self {
        let note = note.into();
        self.suggestion = Some(match self.suggestion.take() {
            Some(suggestion) => format!("{suggestion}\n{note}"),
            None => note,
        });
        self
    }

    pub fn kind(&self) -> &ErrorKind {
        &self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    pub fn suggestion(&self) -> Option<&str> {
        self.suggestion.as_deref()
    }
}

impl fmt::Display for LnkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(path) = &self.path {
            write!(f, ": {}", path.display())?;
        }
        if let Some(suggestion) = &self.suggestion {
            write!(f, " ({suggestion})")?;
        }
        Ok(())
    }
}

impl error::Error for LnkError {}

#[cfg(test)]
mod tests {
    use super::{ErrorKind, LnkError};

    #[test]
    fn display_includes_optional_path_and_suggestion() {
        let err = LnkError::new(ErrorKind::Environment, "failed")
            .with_path("/tmp/lnk")
            .with_suggestion("try again");

        assert_eq!(err.to_string(), "failed: /tmp/lnk (try again)");
    }
}
