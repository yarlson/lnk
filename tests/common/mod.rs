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

#[allow(dead_code)]
pub fn run_lnk(repo_path: &Path, args: &[&str]) -> Output {
    lnk_command(repo_path, args)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

#[allow(dead_code)]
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
        .env_remove("XDG_CONFIG_HOME");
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

#[allow(dead_code)]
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
        .output()
        .unwrap()
}

#[allow(dead_code)]
pub fn git_stdout(dir: &Path, args: &[&str]) -> String {
    let output = git_output(dir, args);
    assert_success(&output);
    output_text(&output.stdout)
}

#[allow(dead_code)]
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

fn output_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
