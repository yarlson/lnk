#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn new(prefix: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{now}-{id}"));
        fs::create_dir(&path).unwrap();
        Self { path }
    }

    pub fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.path.join(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn run_lnk(repo_path: &Path, args: &[&str]) -> Output {
    lnk_command(repo_path, args)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

pub fn run_lnk_with_home(repo_path: &Path, home: &Path, args: &[&str]) -> Output {
    lnk_command(repo_path, args)
        .env("LNK_HOME", repo_path)
        .env("HOME", home)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

pub fn lnk_command(repo_path: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lnk"));
    command
        .args(args)
        .env("LNK_HOME", repo_path)
        .env_remove("XDG_CONFIG_HOME")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.autocrlf")
        .env("GIT_CONFIG_VALUE_0", "false");
    command
}

pub fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        output_text(&output.stdout),
        output_text(&output.stderr)
    );
}

pub fn assert_failure(output: &Output) {
    assert!(
        !output.status.success(),
        "command succeeded unexpectedly\nstdout:\n{}\nstderr:\n{}",
        output_text(&output.stdout),
        output_text(&output.stderr)
    );
}

pub fn combined_output(output: &Output) -> String {
    format!(
        "{}{}",
        output_text(&output.stdout),
        output_text(&output.stderr)
    )
}

pub fn git(dir: &Path, args: &[&str]) {
    let output = git_output(dir, args);
    assert_success(&output);
}

pub fn git_output(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.autocrlf")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env_remove("GIT_EDITOR")
        .env_remove("GIT_SEQUENCE_EDITOR")
        .output()
        .unwrap()
}

pub fn git_stdout(dir: &Path, args: &[&str]) -> String {
    let output = git_output(dir, args);
    assert_success(&output);
    output_text(&output.stdout)
}

pub fn seed_repo(root: &TestDir, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let repo = root.join(name);
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Lnk Test"]);
    git(&repo, &["config", "user.email", "lnk@test.invalid"]);
    for (path, content) in files {
        let full_path = repo.join(path);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(full_path, content).unwrap();
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "lnk: seed"]);
    repo
}

/// An initialised lnk repository and an empty home directory inside one temp root.
pub struct Sandbox {
    pub root: TestDir,
    pub repo: PathBuf,
    pub home: PathBuf,
}

impl Sandbox {
    pub fn new(prefix: &str) -> Self {
        let root = TestDir::new(prefix);
        let repo = root.join("lnk");
        let home = root.join("home");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&home).unwrap();
        git(&repo, &["init", "-b", "main"]);
        configure_git(&repo);
        Self { root, repo, home }
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = lnk_command(&self.repo, args);
        command
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .env("PWD", &self.home)
            .env("NO_COLOR", "1");
        command
    }

    pub fn lnk(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Runs lnk, requires success and returns the combined output.
    pub fn ok(&self, args: &[&str]) -> String {
        let output = self.lnk(args);
        assert_success(&output);
        combined_output(&output)
    }

    /// Runs lnk, requires failure and returns the combined output.
    pub fn fail(&self, args: &[&str]) -> String {
        let output = self.lnk(args);
        assert_failure(&output);
        combined_output(&output)
    }

    pub fn write(&self, relative: &str, content: &str) -> PathBuf {
        write_file(&self.home, relative, content)
    }

    pub fn home_path(&self, relative: &str) -> PathBuf {
        self.home.join(relative)
    }

    pub fn index(&self, name: &str) -> String {
        fs::read_to_string(self.repo.join(name)).unwrap_or_default()
    }

    pub fn status(&self) -> String {
        git_stdout(&self.repo, &["status", "--porcelain"])
    }
}

pub fn configure_git(repo: &Path) {
    git(repo, &["config", "user.name", "Lnk Test"]);
    git(repo, &["config", "user.email", "lnk@test.invalid"]);
    git(repo, &["config", "core.autocrlf", "false"]);
}

pub fn write_file(base: &Path, relative: &str, content: &str) -> PathBuf {
    let path = base.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, content).unwrap();
    path
}

pub fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
}

pub fn assert_regular_file(path: &Path, content: &str) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(
        metadata.file_type().is_file(),
        "{} is not a regular file",
        path.display()
    );
    assert_eq!(fs::read_to_string(path).unwrap(), content);
}

#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// Git for Windows runs `#!/bin/sh` hooks itself and has no executable bit.
pub fn install_failing_pre_commit_hook(repo: &Path) {
    let hook = repo.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    set_mode(&hook, 0o755);
}

pub fn symlink_file(target: impl AsRef<Path>, link: impl AsRef<Path>) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(native(target.as_ref()), link).unwrap();
}

pub fn symlink_dir(target: impl AsRef<Path>, link: impl AsRef<Path>) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(native(target.as_ref()), link).unwrap();
}

/// Windows does not follow a relative link target that contains `/`.
#[cfg(windows)]
fn native(target: &Path) -> PathBuf {
    target.components().collect()
}

/// Deletes a link to a file or, as Windows requires, to a directory.
pub fn unlink(link: &Path) {
    assert!(is_symlink(link), "{} is not a link", link.display());
    fs::remove_file(link)
        .or_else(|_| fs::remove_dir(link))
        .unwrap();
}

pub fn commit_count(repo: &Path) -> usize {
    let output = git_output(repo, &["rev-list", "--count", "--all"]);
    output_text(&output.stdout).trim().parse().unwrap()
}

/// Creates a bare repository, and pushes the current state of `repo` to it.
pub fn push_to_new_remote(root: &TestDir, repo: &Path) -> PathBuf {
    let remote = root.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "--initial-branch=main"]);
    git(repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(repo, &["push", "-u", "origin", "main"]);
    remote
}

fn output_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
