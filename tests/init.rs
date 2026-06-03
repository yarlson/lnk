mod common;

use std::{fs, process::Command};

use common::{TestDir, assert_success, combined_output, git, run_lnk, seed_repo};

#[test]
fn init_creates_empty_lnk_repo() {
    let root = TestDir::new("lnk-init");
    let repo = root.join("lnk");

    let output = run_lnk(&repo, &["--no-emoji", "init"]);

    assert_success(&output);
    assert!(repo.join(".git").exists());
    let text = combined_output(&output);
    assert!(text.contains("Initialized empty lnk repository"));
    assert!(text.contains("lnk add <file>"));
    assert!(text.contains("git remote add origin <url>"));
}

#[test]
fn init_adopts_existing_lnk_repo() {
    let root = TestDir::new("lnk-init");
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Lnk Test"]);
    git(&repo, &["config", "user.email", "lnk@test.invalid"]);
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "lnk: seed"]);

    let output = run_lnk(&repo, &["--no-emoji", "init"]);

    assert_success(&output);
    assert!(combined_output(&output).contains("Existing lnk repository adopted"));
}

#[test]
fn init_rejects_existing_non_lnk_git_repo() {
    let root = TestDir::new("lnk-init");
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Lnk Test"]);
    git(&repo, &["config", "user.email", "lnk@test.invalid"]);
    fs::write(repo.join("README.md"), "manual repo").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "manual setup"]);

    let output = run_lnk(&repo, &["--no-emoji", "init"]);

    assert_failure(&output);
    let text = combined_output(&output);
    assert!(text.contains("existing Git repository"));
    assert!(text.contains("backup or move"));
}

#[test]
fn init_clones_remote_and_prints_host_hints() {
    let root = TestDir::new("lnk-init");
    let remote = seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n"),
            (".lnk.work", ".zshrc\n"),
            (".lnk.laptop", ".gitconfig\n"),
        ],
    );
    let repo = root.join("lnk");

    let output = run_lnk(
        &repo,
        &["--no-emoji", "init", "-r", remote.to_str().unwrap()],
    );

    assert_success(&output);
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    let upstream = git_stdout(&repo, &["rev-parse", "--abbrev-ref", "@{u}"]);
    assert_eq!(upstream.trim(), "origin/main");
    let text = combined_output(&output);
    assert!(text.contains("No bootstrap script found"));
    assert!(text.contains("lnk pull"));
    assert!(text.contains("lnk pull --host laptop"));
    assert!(text.contains("lnk pull --host work"));
}

#[test]
fn init_refuses_clone_when_managed_content_exists() {
    let root = TestDir::new("lnk-init");
    let remote = seed_repo(&root, "remote", &[(".lnk", ".bashrc\n")]);
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join(".lnk"), ".vimrc\n").unwrap();

    let output = run_lnk(
        &repo,
        &[
            "--no-emoji",
            "init",
            "-r",
            remote.to_str().unwrap(),
            "--no-bootstrap",
        ],
    );

    assert_failure(&output);
    assert!(combined_output(&output).contains("lnk pull"));
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".vimrc\n");
}

#[test]
fn init_force_clones_over_existing_managed_content() {
    let root = TestDir::new("lnk-init");
    let remote = seed_repo(&root, "remote", &[(".lnk", ".bashrc\n")]);
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join(".lnk"), ".vimrc\n").unwrap();

    let output = run_lnk(
        &repo,
        &[
            "--no-emoji",
            "init",
            "-r",
            remote.to_str().unwrap(),
            "--force",
            "--no-bootstrap",
        ],
    );

    assert_success(&output);
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    assert!(combined_output(&output).contains("Using --force flag"));
}

#[test]
fn init_no_bootstrap_skips_existing_script() {
    let root = TestDir::new("lnk-init");
    let remote = seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n"),
            ("bootstrap.sh", "echo should-not-run > boot.txt\n"),
        ],
    );
    let repo = root.join("lnk");

    let output = run_lnk(
        &repo,
        &[
            "--no-emoji",
            "init",
            "-r",
            remote.to_str().unwrap(),
            "--no-bootstrap",
        ],
    );

    assert_success(&output);
    assert!(!repo.join("boot.txt").exists());
    assert!(combined_output(&output).contains("Skipped bootstrap (--no-bootstrap)"));
}

fn git_stdout(dir: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_success(&output);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_failure(output: &std::process::Output) {
    assert!(
        !output.status.success(),
        "command succeeded unexpectedly\n{}",
        combined_output(output)
    );
}
