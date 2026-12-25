mod common;

use std::fs;

use common::{TestDir, assert_success, combined_output, git, run_lnk, seed_repo};

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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
#[test]
fn bootstrap_leaves_a_committed_script_unchanged() {
    use std::os::unix::fs::PermissionsExt;

    let root = TestDir::new("lnk-bootstrap");
    let repo = seed_repo(&root, "lnk", &[("bootstrap.sh", "true\n")]);
    common::set_mode(&repo.join("bootstrap.sh"), 0o644);

    assert_success(&run_lnk(&repo, &["bootstrap"]));

    let mode = fs::metadata(repo.join("bootstrap.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);
    assert_eq!(common::git_stdout(&repo, &["status", "--porcelain"]), "");
}

#[cfg(unix)]
#[test]
fn quiet_bootstrap_runs_the_script_and_prints_nothing() {
    let root = TestDir::new("lnk-bootstrap");
    let script = "echo to-stdout\necho to-stderr >&2\necho ran > ran.txt\n";
    let remote = seed_repo(&root, "remote", &[("bootstrap.sh", script)]);
    let repo = root.join("lnk");

    for args in [
        vec!["--quiet", "init", "-r", remote.to_str().unwrap()],
        vec!["--quiet", "bootstrap"],
    ] {
        let output = run_lnk(&repo, &args);

        assert_success(&output);
        assert_eq!(combined_output(&output), "", "{args:?}");
        assert_eq!(fs::read_to_string(repo.join("ran.txt")).unwrap(), "ran\n");
        fs::remove_file(repo.join("ran.txt")).unwrap();
    }
}

#[test]
fn a_directory_named_bootstrap_sh_is_not_a_script() {
    let root = TestDir::new("lnk-bootstrap");
    let repo = seed_repo(&root, "lnk", &[("bootstrap.sh/file", "data\n")]);

    let output = run_lnk(&repo, &["--no-emoji", "bootstrap"]);

    assert_success(&output);
    assert!(combined_output(&output).contains("No bootstrap script found"));
}

#[cfg(unix)]
#[test]
fn manual_bootstrap_fails_when_the_script_fails() {
    let root = TestDir::new("lnk-bootstrap");
    let repo = seed_repo(&root, "lnk", &[("bootstrap.sh", "echo started\nexit 7\n")]);

    let output = run_lnk(&repo, &["--no-emoji", "bootstrap"]);

    assert_eq!(output.status.code(), Some(1));
    let text = combined_output(&output);
    assert!(text.contains("started"), "{text}");
    assert!(text.contains("bootstrap script failed"), "{text}");
    assert!(text.contains('7'), "{text}");
    assert!(!text.contains("completed successfully"), "{text}");
}
