mod common;

use std::{fs, path::Path};

use common::{
    TestDir, assert_success, combined_output, git, git_output, git_stdout, run_lnk_with_home,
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
