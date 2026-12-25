mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{
    Sandbox, TestDir, assert_regular_file, assert_success, combined_output, git, git_output,
    git_stdout, run_lnk_with_home,
};

#[test]
fn dry_run_reports_issues_without_mutation() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".bashrc\n.missing\n").unwrap();
    fs::write(repo.join(".bashrc"), "repo bash\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor", "--dry-run"]);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("Doctor dry run"));
    assert!(text.contains("Broken symlink"));
    assert!(text.contains(".bashrc"));
    assert!(text.contains("Invalid entry"));
    assert!(text.contains(".missing"));
    assert_eq!(
        fs::read_to_string(repo.join(".lnk")).unwrap(),
        ".bashrc\n.missing\n"
    );
    assert!(!home.join(".bashrc").exists());
}

#[test]
fn doctor_prunes_single_invalid_missing_storage_entry_and_commits_singular_message() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".missing\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor"]);

    assert_success(&output);
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), "");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: cleaned 1 invalid entry"
    );
    assert!(combined_output(&output).contains("Removed 1 invalid entry"));
}

#[test]
fn doctor_repairs_broken_symlink_and_prunes_escape_entry_in_one_run() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".bashrc\n../escape\n").unwrap();
    fs::write(repo.join(".bashrc"), "repo bash\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor"]);

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(home.join(".bashrc")).unwrap(),
        "repo bash\n"
    );
    assert_relative_symlink(&home.join(".bashrc"));
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: cleaned 1 invalid entry"
    );
}

#[test]
fn doctor_backs_up_existing_real_file_during_repair() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".vimrc\n").unwrap();
    fs::write(repo.join(".vimrc"), "repo vim\n").unwrap();
    fs::write(home.join(".vimrc"), "user vim\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor"]);

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(home.join(".vimrc")).unwrap(),
        "repo vim\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".vimrc.lnk-backup")).unwrap(),
        "user vim\n"
    );
    let text = combined_output(&output);
    assert!(text.contains("Backed up 1 existing file"));
    assert!(text.contains(".vimrc.lnk-backup"));
}

#[test]
fn doctor_does_not_prune_invalid_entries_when_repair_fails() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".vimrc\n.missing\n").unwrap();
    fs::write(repo.join(".vimrc"), "repo vim\n").unwrap();
    fs::write(home.join(".vimrc"), "user vim\n").unwrap();
    fs::write(home.join(".vimrc.lnk-backup"), "old backup\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor"]);

    assert!(!output.status.success());
    assert!(combined_output(&output).contains("backup path already exists"));
    assert_eq!(
        fs::read_to_string(repo.join(".lnk")).unwrap(),
        ".vimrc\n.missing\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".vimrc")).unwrap(),
        "user vim\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".vimrc.lnk-backup")).unwrap(),
        "old backup\n"
    );
    assert!(
        !git_output(&repo, &["rev-parse", "--verify", "HEAD"])
            .status
            .success()
    );
}

#[test]
fn doctor_reports_no_issues_when_managed_symlink_is_valid() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".gitconfig", "[user]\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&file)],
    ));

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor"]);

    assert_success(&output);
    assert!(combined_output(&output).contains("No issues found"));
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: added .gitconfig"
    );
}

#[test]
fn doctor_prunes_multiple_invalid_entries_with_plural_commit_message() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".missing\n../escape\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor"]);

    assert_success(&output);
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), "");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: cleaned 2 invalid entries"
    );
}

#[test]
fn doctor_host_scope_isolated_from_common_scope() {
    let root = TestDir::new("lnk-doctor");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    fs::write(repo.join(".lnk.work"), ".zshrc\n.missing-host\n").unwrap();
    fs::create_dir_all(repo.join("work.lnk")).unwrap();
    fs::write(repo.join("work.lnk/.zshrc"), "host zsh\n").unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "doctor", "--host", "work"]);

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(home.join(".zshrc")).unwrap(),
        "host zsh\n"
    );
    assert!(!home.join(".bashrc").exists());
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    assert_eq!(
        fs::read_to_string(repo.join(".lnk.work")).unwrap(),
        ".zshrc\n"
    );
    assert!(combined_output(&output).contains("host: work"));
}

fn init_repo(root: &TestDir) -> std::path::PathBuf {
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.name", "Lnk Test"]);
    git(&repo, &["config", "user.email", "lnk@test.invalid"]);
    repo
}

fn write_file(home: &Path, relative: impl AsRef<Path>, content: &str) -> std::path::PathBuf {
    let path = home.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, content).unwrap();
    path
}

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn assert_relative_symlink(path: &Path) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(metadata.file_type().is_symlink());
    assert!(!fs::read_link(path).unwrap().is_absolute());
}

/// A stored `out/file`, whose home path leads out of the home directory.
fn sandbox_with_unsafe_entry() -> (Sandbox, PathBuf) {
    let sandbox = Sandbox::new("lnk-doctor");
    let external = sandbox.root.join("external");
    let precious = common::write_file(&external, "file", "precious\n");
    common::symlink_dir(&external, sandbox.home_path("out"));
    common::write_file(&sandbox.repo, "out/file", "stored\n");
    common::write_file(&sandbox.repo, ".vimrc", "stored\n");
    set_index(&sandbox, "out/file\n");
    (sandbox, precious)
}

fn set_index(sandbox: &Sandbox, entries: &str) {
    fs::write(sandbox.repo.join(".lnk"), entries).unwrap();
    git(&sandbox.repo, &["add", "-A"]);
    git(&sandbox.repo, &["commit", "-m", "lnk: seed"]);
}

#[test]
fn unsafe_entries_fail_a_repair_but_not_a_preview() {
    let (sandbox, precious) = sandbox_with_unsafe_entry();

    let preview = sandbox.ok(&["--no-emoji", "doctor", "--dry-run"]);
    assert!(preview.contains("Refused to repair"), "{preview}");
    assert!(preview.contains("out/file"), "{preview}");
    assert!(!preview.contains("without --dry-run"), "{preview}");

    let text = sandbox.fail(&["--no-emoji", "doctor"]);
    assert!(text.contains("could not repair the repository"), "{text}");
    assert!(text.contains("could not be repaired safely"), "{text}");
    assert_eq!(sandbox.fail(&["--quiet", "doctor"]), "");

    assert_regular_file(&precious, "precious\n");
    assert_eq!(sandbox.index(".lnk"), "out/file\n");
}

#[test]
fn repairs_the_other_entries_when_some_are_unsafe() {
    for quiet in [false, true] {
        let (sandbox, precious) = sandbox_with_unsafe_entry();
        set_index(&sandbox, ".gone\n.vimrc\nout/file\n");

        let preview = sandbox.ok(&["--no-emoji", "doctor", "--dry-run"]);
        assert!(preview.contains("without --dry-run"), "{preview}");

        if quiet {
            assert_eq!(sandbox.fail(&["--quiet", "doctor"]), "");
        } else {
            let text = sandbox.fail(&["--no-emoji", "doctor"]);
            assert!(text.contains("partially repaired"), "{text}");
            assert!(text.contains("Repaired 1 symlink:"), "{text}");
            assert!(text.contains("Removed 1 invalid entry:"), "{text}");
        }

        assert!(common::is_symlink(&sandbox.home_path(".vimrc")));
        assert_eq!(sandbox.index(".lnk"), ".vimrc\nout/file\n");
        assert_regular_file(&precious, "precious\n");
    }
}

#[test]
fn counts_only_what_was_really_repaired() {
    let sandbox = Sandbox::new("lnk-doctor");
    common::write_file(&sandbox.repo, "app/file", "stored\n");
    // The link for `app` puts `app/file` inside the repository.
    set_index(&sandbox, "app\napp/file\napp\n");

    let preview = sandbox.ok(&["--no-emoji", "doctor", "--dry-run"]);
    assert_eq!(preview.matches("      app\n").count(), 1, "{preview}");
    let text = sandbox.fail(&["--no-emoji", "doctor"]);

    assert!(text.contains("Repaired 1 symlink:"), "{text}");
    assert!(text.contains("partially repaired"), "{text}");
    assert_regular_file(&sandbox.repo.join("app/file"), "stored\n");
}

#[test]
fn a_failed_cleanup_commit_restores_the_index() {
    for committed in [false, true] {
        let sandbox = Sandbox::new("lnk-doctor");
        if committed {
            set_index(&sandbox, ".gone\n");
        } else {
            fs::write(sandbox.repo.join(".lnk"), ".gone\n").unwrap();
        }
        let status = sandbox.status();
        common::install_failing_pre_commit_hook(&sandbox.repo);

        sandbox.fail(&["doctor"]);

        assert_eq!(sandbox.index(".lnk"), ".gone\n", "committed={committed}");
        assert_eq!(sandbox.status(), status, "committed={committed}");
        assert_eq!(
            git_stdout(&sandbox.repo, &["diff", "--cached", "--name-only"]),
            "",
            "committed={committed}"
        );
    }
}

/// The link target needs one `../` for each parent, so in a deep directory it
/// is too long for the system although both files have valid paths.
#[cfg(unix)]
#[test]
fn a_link_that_cannot_be_created_leaves_the_old_file_or_link() {
    let (depth, longest_path) = (
        100,
        if cfg!(target_os = "macos") {
            1024
        } else {
            4096
        },
    );
    for had_link in [false, true] {
        let sandbox = Sandbox::new("lnk-doctor");
        let base = fs::canonicalize(&sandbox.home).unwrap().as_os_str().len();
        let name = "d".repeat((longest_path - base - 40) / depth - 1);
        let relative = format!("{}file", format!("{name}/").repeat(depth));
        common::write_file(&sandbox.repo, &relative, "stored\n");
        fs::write(sandbox.repo.join(".lnk"), format!("{relative}\n")).unwrap();
        let path = sandbox.write(&relative, "mine\n");
        if had_link {
            fs::remove_file(&path).unwrap();
            common::symlink_file("elsewhere", &path);
        }

        let text = sandbox.fail(&["doctor"]);

        assert!(text.contains("failed to create symlink"), "{text}");
        assert!(!text.contains("rollback incomplete"), "{text}");
        if had_link {
            assert_eq!(fs::read_link(&path).unwrap(), Path::new("elsewhere"));
        } else {
            assert_regular_file(&path, "mine\n");
        }
        let parent = fs::read_dir(path.parent().unwrap()).unwrap();
        assert_eq!(parent.count(), 1, "a backup was left behind");
    }
}
