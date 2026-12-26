use std::{
    ffi::{OsStr, OsString},
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
};

use crate::{
    error::{LnkError, Result},
    git,
    paths::{RepoPath, RepoPathInput, RepoPathOrigin, logical_current_dir},
};

#[cfg(unix)]
const DEFAULT_SHELL: &str = "/bin/sh";
#[cfg(unix)]
const SHELL_ENV_VAR: &str = "SHELL";
#[cfg(unix)]
const SHELL_SUGGESTION: &str = "set SHELL to the path of your shell";

#[cfg(windows)]
const DEFAULT_SHELL: &str = "cmd.exe";
#[cfg(windows)]
const SHELL_ENV_VAR: &str = "COMSPEC";
#[cfg(windows)]
const SHELL_SUGGESTION: &str = "set COMSPEC to the path of your shell";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum ShellOrigin {
    AbsoluteOrDefault,
    ResolvedFromCaller,
}

/// Environment inputs used to choose and resolve the interactive shell.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct ShellEnv {
    pub shell: Option<OsString>,
    pub comspec: Option<OsString>,
    pub system_root: Option<OsString>,
    pub path: Option<OsString>,
    pub pathext: Option<OsString>,
    pub caller_dir: Option<PathBuf>,
}

impl ShellEnv {
    /// Reads shell environment variables and the caller's current directory.
    pub fn from_env() -> Self {
        Self {
            shell: std::env::var_os("SHELL"),
            comspec: std::env::var_os("COMSPEC"),
            system_root: std::env::var_os("SystemRoot"),
            path: std::env::var_os("PATH"),
            pathext: std::env::var_os("PATHEXT"),
            caller_dir: logical_current_dir().ok(),
        }
    }
}

/// A validated interactive shell configured to start inside the lnk repository.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct RepoShell {
    repo_path: RepoPath,
    repo_origin: RepoPathOrigin,
    program: OsString,
    shell_origin: ShellOrigin,
}

impl RepoShell {
    /// Resolves the repository and shell from the process environment.
    ///
    /// # Errors
    ///
    /// Returns [`LnkError`] when the repository is not initialized, cannot be
    /// accessed, or the configured shell cannot be resolved.
    pub fn from_env() -> Result<Self> {
        Self::resolve(RepoPathInput::from_env(), ShellEnv::from_env())
    }

    pub(crate) fn resolve(repo_input: RepoPathInput, shell_env: ShellEnv) -> Result<Self> {
        let (repo_path, repo_origin) =
            RepoPath::resolve_with_origin(repo_input, shell_env.caller_dir.as_deref());
        validate_repository(&repo_path)?;

        let (program, shell_origin) = resolve_shell_program(&shell_env)?;
        validate_shell_target(&repo_path, &program)?;

        Ok(Self {
            repo_path,
            repo_origin,
            program,
            shell_origin,
        })
    }

    /// Returns the resolved repository path the shell will start in.
    pub fn repo_path(&self) -> &RepoPath {
        &self.repo_path
    }

    /// Returns the shell executable selected for launch.
    pub fn program(&self) -> &OsStr {
        &self.program
    }

    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.current_dir(self.repo_path.as_path());
        git::clear_repository_overrides(&mut command);

        #[cfg(unix)]
        if self.repo_path.as_path().is_absolute() {
            command.env("PWD", self.repo_path.as_path());
        } else {
            command.env_remove("PWD");
        }
        #[cfg(windows)]
        command.env_remove("PWD");

        if self.repo_origin == RepoPathOrigin::Relative {
            command.env("LNK_HOME", self.repo_path.as_path());
        }
        if self.shell_origin == ShellOrigin::ResolvedFromCaller {
            command.env(SHELL_ENV_VAR, &self.program);
        }

        command
    }

    /// Launches the shell in the repository directory.
    ///
    /// On Unix this replaces the current process via `exec`. On Windows this
    /// spawns the shell, waits for it, and exits the process with the shell's
    /// exit status. Returns an error only when the shell fails to start.
    #[must_use]
    pub fn enter(&self) -> LnkError {
        let mut command = self.command();
        let err = replace_process(&mut command);
        LnkError::environment(format!("failed to start shell: {err}"))
            .with_path(&self.program)
            .with_suggestion(SHELL_SUGGESTION)
    }
}

fn validate_repository(repo_path: &RepoPath) -> Result<()> {
    let git_entry = repo_path.as_path().join(".git");
    match git_entry.try_exists() {
        Ok(true) => Ok(()),
        Ok(false) => Err(LnkError::not_initialized()),
        Err(err) if err.kind() == io::ErrorKind::NotADirectory => Err(LnkError::not_initialized()),
        Err(err) => Err(
            LnkError::filesystem(format!("unable to access lnk repository: {err}"))
                .with_path(repo_path.as_path()),
        ),
    }
}

#[cfg(unix)]
fn validate_shell_target(_repo_path: &RepoPath, _program: &OsStr) -> Result<()> {
    Ok(())
}

#[cfg(windows)]
fn validate_shell_target(repo_path: &RepoPath, program: &OsStr) -> Result<()> {
    if is_unc_path(repo_path.as_path()) && is_cmd_exe(Path::new(program)) {
        return Err(LnkError::environment(
            "cmd.exe does not support network (UNC) working directories",
        )
        .with_path(repo_path.as_path())
        .with_suggestion(
            "set COMSPEC to PowerShell (for example, pwsh.exe) or map the share to a \
                     drive letter",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn is_unc_path(path: &Path) -> bool {
    use std::path::Prefix;

    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
    )
}

#[cfg(windows)]
fn is_cmd_exe(path: &Path) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("cmd") || name.eq_ignore_ascii_case("cmd.exe")
        })
}

fn resolve_shell_program(env: &ShellEnv) -> Result<(OsString, ShellOrigin)> {
    #[cfg(unix)]
    {
        match non_empty_value(env.shell.as_deref()) {
            Some(program) => resolve_configured_program(program, env),
            None => Ok((
                OsString::from(DEFAULT_SHELL),
                ShellOrigin::AbsoluteOrDefault,
            )),
        }
    }
    #[cfg(windows)]
    {
        if let Some(program) = non_empty_value(env.comspec.as_deref()) {
            return resolve_configured_program(program, env);
        }
        if let Some(root) = non_empty_value(env.system_root.as_deref())
            && Path::new(root).is_absolute()
        {
            return Ok((
                PathBuf::from(root)
                    .join("System32")
                    .join(DEFAULT_SHELL)
                    .into_os_string(),
                ShellOrigin::AbsoluteOrDefault,
            ));
        }
        resolve_configured_program(OsStr::new(DEFAULT_SHELL), env)
    }
}

/// Treats empty and whitespace-only values as unset while preserving spaces in
/// real paths (such as `C:\Program Files\...`) and raw non-UTF-8 Unix paths.
fn non_empty_value(value: Option<&OsStr>) -> Option<&OsStr> {
    let value = value?;
    if value.is_empty() || value.to_str().is_some_and(|text| text.trim().is_empty()) {
        return None;
    }
    Some(value)
}

/// Resolves relative and `PATH`-based shell names against the caller's working
/// directory and `PATH` before `Command::current_dir(repo)` changes directory.
fn resolve_configured_program(program: &OsStr, env: &ShellEnv) -> Result<(OsString, ShellOrigin)> {
    let path = Path::new(program);
    if path.is_absolute() {
        return Ok((program.to_os_string(), ShellOrigin::AbsoluteOrDefault));
    }
    if is_bare_program_name(path) {
        let resolved = find_in_path(program, env).ok_or_else(|| {
            LnkError::environment("failed to start shell: executable not found in PATH")
                .with_path(program)
                .with_suggestion(SHELL_SUGGESTION)
        })?;
        return Ok((resolved.into_os_string(), ShellOrigin::ResolvedFromCaller));
    }

    let resolved = anchor_relative_program(path, env.caller_dir.as_deref()).ok_or_else(|| {
        LnkError::environment(
            "failed to resolve relative shell path: current directory is unavailable",
        )
        .with_path(program)
        .with_suggestion(SHELL_SUGGESTION)
    })?;
    Ok((resolved.into_os_string(), ShellOrigin::ResolvedFromCaller))
}

fn anchor_relative_program(path: &Path, caller_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = caller_dir {
        let joined = dir.join(path);
        if joined.is_absolute() {
            return Some(joined);
        }
    }
    #[cfg(windows)]
    if let Ok(abs) = std::path::absolute(path) {
        return Some(abs);
    }
    None
}

fn find_in_path(program: &OsStr, env: &ShellEnv) -> Option<PathBuf> {
    let path_env = env.path.as_deref()?;
    for entry in std::env::split_paths(path_env) {
        let dir = if entry.as_os_str().is_empty() {
            #[cfg(unix)]
            {
                env.caller_dir.clone()?
            }
            #[cfg(windows)]
            {
                continue;
            }
        } else if entry.is_absolute() {
            entry
        } else if let Some(caller_dir) = env.caller_dir.as_deref() {
            let joined = caller_dir.join(entry);
            if joined.is_absolute() {
                joined
            } else {
                continue;
            }
        } else {
            continue;
        };

        if let Some(found) = executable_in_dir(&dir, program, env.pathext.as_deref()) {
            return Some(found);
        }
    }
    None
}

#[cfg(unix)]
fn executable_in_dir(dir: &Path, program: &OsStr, _pathext: Option<&OsStr>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let candidate = dir.join(program);
    let metadata = fs::metadata(&candidate).ok()?;
    (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0).then_some(candidate)
}

#[cfg(windows)]
fn executable_in_dir(dir: &Path, program: &OsStr, pathext: Option<&OsStr>) -> Option<PathBuf> {
    let candidate = dir.join(program);
    if candidate.extension().is_some() {
        return fs::metadata(&candidate)
            .is_ok_and(|metadata| metadata.is_file())
            .then_some(candidate);
    }

    let pathext = pathext
        .and_then(OsStr::to_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    for ext in pathext.split(';').filter(|ext| !ext.is_empty()) {
        let mut with_ext = program.to_os_string();
        with_ext.push(ext);
        let candidate = dir.join(with_ext);
        if fs::metadata(&candidate).is_ok_and(|metadata| metadata.is_file()) {
            return Some(candidate);
        }
    }
    None
}

fn is_bare_program_name(path: &Path) -> bool {
    let mut components = path.components();
    let single_normal =
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();
    single_normal
        && !path
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .any(|byte| *byte == b'/' || (cfg!(windows) && (*byte == b'\\' || *byte == b':')))
}

#[cfg(unix)]
fn replace_process(command: &mut Command) -> io::Error {
    use std::os::unix::process::CommandExt;

    command.exec()
}

#[cfg(windows)]
fn replace_process(command: &mut Command) -> io::Error {
    let _ctrl_guard = ConsoleCtrlGuard::install();
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(err) => err,
    }
}

#[cfg(windows)]
struct ConsoleCtrlGuard {
    installed: bool,
}

#[cfg(windows)]
impl ConsoleCtrlGuard {
    fn install() -> Self {
        // SAFETY: `ignore_ctrl_events` matches Win32's `PHANDLER_ROUTINE` ABI,
        // accesses no shared Rust state, and remains valid for the process lifetime.
        let installed = unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl_events), 1) != 0 };
        Self { installed }
    }
}

#[cfg(windows)]
impl Drop for ConsoleCtrlGuard {
    fn drop(&mut self) {
        if self.installed {
            // SAFETY: `ignore_ctrl_events` was registered by `ConsoleCtrlGuard::install`.
            let _ = unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl_events), 0) };
        }
    }
}

#[cfg(windows)]
const CTRL_C_EVENT: u32 = 0;

#[cfg(windows)]
const CTRL_BREAK_EVENT: u32 = 1;

#[cfg(windows)]
type HandlerRoutine = unsafe extern "system" fn(u32) -> i32;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<HandlerRoutine>, add: i32) -> i32;
}

#[cfg(windows)]
unsafe extern "system" fn ignore_ctrl_events(ctrl_type: u32) -> i32 {
    i32::from(matches!(ctrl_type, CTRL_C_EVENT | CTRL_BREAK_EVENT))
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        ffi::{OsStr, OsString},
        fs,
        path::PathBuf,
    };

    use super::{RepoShell, ShellEnv, ShellOrigin, resolve_shell_program};
    use crate::{
        error::ErrorKind,
        git::{self, Git},
        paths::RepoPathInput,
        test_support::TestDir,
    };

    fn repo_input(lnk_home: PathBuf) -> RepoPathInput {
        RepoPathInput {
            lnk_home: Some(lnk_home),
            xdg_config_home: None,
            home_dir: None,
        }
    }

    fn test_shell_env(caller_dir: PathBuf) -> ShellEnv {
        ShellEnv {
            shell: Some(OsString::from("/bin/sh")),
            comspec: Some(OsString::from(r"C:\Windows\System32\cmd.exe")),
            system_root: None,
            path: std::env::var_os("PATH"),
            pathext: std::env::var_os("PATHEXT"),
            caller_dir: Some(caller_dir),
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_shell_resolution_falls_back_on_missing_empty_or_whitespace() {
        for value in [
            None,
            Some(OsString::new()),
            Some(OsString::from("   \t\n ")),
        ] {
            let env = ShellEnv {
                shell: value.clone(),
                caller_dir: Some(PathBuf::from("/caller")),
                ..ShellEnv::default()
            };
            assert_eq!(
                resolve_shell_program(&env).unwrap(),
                (OsString::from("/bin/sh"), ShellOrigin::AbsoluteOrDefault),
                "{value:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_shell_resolution_preserves_spaces_and_non_utf8_paths() {
        use std::os::unix::ffi::OsStrExt;

        let spaced = ShellEnv {
            shell: Some(OsString::from("/opt/my shells/zsh")),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&spaced).unwrap(),
            (
                OsString::from("/opt/my shells/zsh"),
                ShellOrigin::AbsoluteOrDefault
            )
        );

        let raw = OsStr::from_bytes(b"/opt/sh-\xff").to_os_string();
        let non_utf8 = ShellEnv {
            shell: Some(raw.clone()),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&non_utf8).unwrap(),
            (raw, ShellOrigin::AbsoluteOrDefault)
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_relative_shell_preserves_parent_components_without_lexical_collapse() {
        let env = ShellEnv {
            shell: Some(OsString::from("tmp/../bin/sh")),
            caller_dir: Some(PathBuf::from("/caller")),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&env).unwrap(),
            (
                OsString::from("/caller/tmp/../bin/sh"),
                ShellOrigin::ResolvedFromCaller
            )
        );

        let missing_cwd = ShellEnv {
            shell: Some(OsString::from("./my-shell")),
            caller_dir: None,
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&missing_cwd).unwrap_err().kind(),
            &ErrorKind::Environment
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_bare_shell_resolves_against_caller_path_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TestDir::new("lnk-cd-path-lookup");
        let caller_bin = dir.path().join("bin");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&caller_bin).unwrap();
        fs::create_dir_all(&repo).unwrap();
        let fake_sh = caller_bin.join("mysh");
        fs::write(&fake_sh, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&fake_sh, fs::Permissions::from_mode(0o755)).unwrap();
        let repo_only = repo.join("repo-only-sh");
        fs::write(&repo_only, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&repo_only, fs::Permissions::from_mode(0o755)).unwrap();

        let found = ShellEnv {
            shell: Some(OsString::from("mysh")),
            path: Some(OsString::from("bin:/usr/bin")),
            caller_dir: Some(dir.path().to_path_buf()),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&found).unwrap(),
            (fake_sh.into_os_string(), ShellOrigin::ResolvedFromCaller)
        );

        let missing = ShellEnv {
            shell: Some(OsString::from("repo-only-sh")),
            path: Some(OsString::from(".:/usr/bin")),
            caller_dir: Some(dir.path().to_path_buf()),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&missing).unwrap_err().kind(),
            &ErrorKind::Environment
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_shell_resolution_uses_comspec_then_system_root_and_rejects_unc_cmd() {
        let comspec_env = ShellEnv {
            comspec: Some(OsString::from(r"C:\Program Files\PowerShell\7\pwsh.exe")),
            system_root: Some(OsString::from(r"C:\Windows")),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&comspec_env).unwrap(),
            (
                OsString::from(r"C:\Program Files\PowerShell\7\pwsh.exe"),
                ShellOrigin::AbsoluteOrDefault
            )
        );

        let root_env = ShellEnv {
            comspec: Some(OsString::from("   ")),
            system_root: Some(OsString::from(r"C:\Windows")),
            ..ShellEnv::default()
        };
        assert_eq!(
            resolve_shell_program(&root_env).unwrap(),
            (
                OsString::from(r"C:\Windows\System32\cmd.exe"),
                ShellOrigin::AbsoluteOrDefault
            )
        );

        let unc =
            crate::paths::RepoPath::resolve(repo_input(PathBuf::from(r"\\server\share\dotfiles")));
        let err = super::validate_shell_target(&unc, OsStr::new(r"C:\Windows\System32\cmd.exe"))
            .unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::Environment);
        assert!(super::validate_shell_target(&unc, OsStr::new(r"C:\pwsh.exe")).is_ok());
    }

    #[test]
    fn resolve_requires_initialized_repository() {
        let dir = TestDir::new("lnk-cd-uninit");
        let missing = dir.path().join("missing");
        let err = RepoShell::resolve(
            repo_input(missing),
            test_shell_env(dir.path().to_path_buf()),
        )
        .unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::NotInitialized);
        assert_eq!(err.suggestion(), Some("run 'lnk init' first"));

        let uninit = dir.path().join("plain");
        fs::create_dir_all(&uninit).unwrap();
        let err = RepoShell::resolve(repo_input(uninit), test_shell_env(dir.path().to_path_buf()))
            .unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::NotInitialized);

        let regular_file = dir.path().join("not-a-dir");
        fs::write(&regular_file, "data").unwrap();
        let err = RepoShell::resolve(
            repo_input(regular_file),
            test_shell_env(dir.path().to_path_buf()),
        )
        .unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::NotInitialized);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_propagates_filesystem_errors_instead_of_reporting_uninitialized() {
        let dir = TestDir::new("lnk-cd-fs-err");
        let too_long = dir.path().join("a".repeat(4096));
        let err = RepoShell::resolve(
            repo_input(too_long),
            test_shell_env(dir.path().to_path_buf()),
        )
        .unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::FileSystem);
    }

    #[test]
    fn resolve_accepts_initialized_repo_without_commits_and_builds_command() {
        let dir = TestDir::new("lnk-cd-init");
        let repo = dir.path().join("dotfiles");
        fs::create_dir_all(&repo).unwrap();
        Git::new(&repo).init().unwrap();

        let shell = RepoShell::resolve(
            repo_input(repo.clone()),
            test_shell_env(dir.path().to_path_buf()),
        )
        .unwrap();

        let command = shell.command();
        assert_eq!(command.get_current_dir(), Some(repo.as_path()));

        let envs: HashMap<&OsStr, Option<&OsStr>> = command.get_envs().collect();
        for override_name in git::REPOSITORY_OVERRIDES {
            assert_eq!(
                envs.get(OsStr::new(override_name)),
                Some(&None),
                "{override_name} should be removed"
            );
        }

        #[cfg(unix)]
        assert_eq!(envs.get(OsStr::new("PWD")), Some(&Some(repo.as_os_str())));
        #[cfg(windows)]
        assert_eq!(envs.get(OsStr::new("PWD")), Some(&None));

        assert!(!envs.contains_key(OsStr::new("LNK_HOME")));
        assert!(!envs.contains_key(OsStr::new(super::SHELL_ENV_VAR)));
    }

    #[test]
    fn relative_repo_config_exports_resolved_lnk_home() {
        let dir = TestDir::new("lnk-cd-relative");
        let repo = dir.path().join("dotfiles");
        fs::create_dir_all(&repo).unwrap();
        Git::new(&repo).init().unwrap();

        let shell = RepoShell::resolve(
            repo_input(PathBuf::from("dotfiles")),
            test_shell_env(dir.path().to_path_buf()),
        )
        .unwrap();

        assert_eq!(shell.repo_path().as_path(), repo.as_path());
        let command = shell.command();
        let envs: HashMap<&OsStr, Option<&OsStr>> = command.get_envs().collect();
        assert_eq!(
            envs.get(OsStr::new("LNK_HOME")),
            Some(&Some(repo.as_os_str()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn relative_shell_exports_resolved_shell_variable() {
        let dir = TestDir::new("lnk-cd-rel-shell-env");
        let repo = dir.path().join("dotfiles");
        fs::create_dir_all(&repo).unwrap();
        Git::new(&repo).init().unwrap();

        let env = ShellEnv {
            shell: Some(OsString::from("./my-shell")),
            caller_dir: Some(dir.path().to_path_buf()),
            ..ShellEnv::default()
        };
        let shell = RepoShell::resolve(repo_input(repo), env).unwrap();
        let expected = dir.path().join("./my-shell");
        let command = shell.command();
        let envs: HashMap<&OsStr, Option<&OsStr>> = command.get_envs().collect();
        assert_eq!(
            envs.get(OsStr::new("SHELL")),
            Some(&Some(expected.as_os_str()))
        );
    }
}
