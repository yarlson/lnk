mod common;

use std::fs;

use common::{TestDir, assert_success, combined_output, git, run_lnk, seed_repo};

#[test]
fn init_runs_bootstrap_after_clone() {
    let root = TestDir::new("lnk-bootstrap");
    let remote = seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n"),
            (
                "bootstrap.sh",
                "echo bootstrap-output\necho booted > boot.txt\n",
            ),
        ],
    );
    let repo = root.join("lnk");

    let output = run_lnk(
        &repo,
        &["--no-emoji", "init", "-r", remote.to_str().unwrap()],
    );

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join("boot.txt")).unwrap(),
        "booted\n"
    );
    let text = combined_output(&output);
    assert!(text.contains("Found bootstrap script"));
    assert!(text.contains("bootstrap-output"));
    assert!(text.contains("Bootstrap completed successfully!"));
}

#[test]
fn init_reports_bootstrap_failure_without_rolling_back_clone() {
    let root = TestDir::new("lnk-bootstrap");
    let remote = seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n"),
            ("bootstrap.sh", "echo before-failure\nexit 7\n"),
        ],
    );
    let repo = root.join("lnk");

    let output = run_lnk(
        &repo,
        &["--no-emoji", "init", "-r", remote.to_str().unwrap()],
    );

    assert_success(&output);
    assert!(repo.join(".git").exists());
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    let text = combined_output(&output);
    assert!(text.contains("before-failure"));
    assert!(text.contains("Bootstrap script failed"));
    assert!(text.contains("lnk bootstrap"));
}

#[test]
fn bootstrap_runs_script_manually() {
    let root = TestDir::new("lnk-bootstrap");
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("bootstrap.sh"),
        "echo manual-bootstrap\necho manual > manual.txt\n",
    )
    .unwrap();

    let output = run_lnk(&repo, &["--no-emoji", "bootstrap"]);

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join("manual.txt")).unwrap(),
        "manual\n"
    );
    #[cfg(unix)]
    assert_bootstrap_mode_0755(&repo);
    let text = combined_output(&output);
    assert!(text.contains("Running bootstrap script"));
    assert!(text.contains("manual-bootstrap"));
}

#[test]
fn bootstrap_prints_no_script_template() {
    let root = TestDir::new("lnk-bootstrap");
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);

    let output = run_lnk(&repo, &["--no-emoji", "bootstrap"]);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("No bootstrap script found"));
    assert!(text.contains("Create a bootstrap.sh file"));
}

#[cfg(unix)]
fn assert_bootstrap_mode_0755(repo: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;

    let mode = fs::metadata(repo.join("bootstrap.sh"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o755);
}
