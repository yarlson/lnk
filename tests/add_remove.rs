mod common;

use std::{fs, path::Path};

use common::{
    TestDir, assert_failure, assert_success, combined_output, git, git_output, git_stdout,
    install_failing_pre_commit_hook, run_lnk_with_home,
};

#[test]
fn single_add_moves_file_to_repo_creates_relative_symlink_and_commits() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".bashrc", "export PATH\n");

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "add", path(&file)]);

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join(".bashrc")).unwrap(),
        "export PATH\n"
    );
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    assert_relative_symlink(&file);
    assert_eq!(fs::read_to_string(&file).unwrap(), "export PATH\n");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: added .bashrc"
    );
    assert!(combined_output(&output).contains("Added .bashrc to lnk"));
}

#[test]
fn multi_add_uses_one_commit_and_truncates_output_after_five_entries() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let files = (0..6)
        .map(|index| write_file(&home, format!(".file{index}"), "data\n"))
        .collect::<Vec<_>>();
    let args = add_args(&files);

    let output = run_lnk_with_home(&repo, &home, &args);

    assert_success(&output);
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: added 6 files"
    );
    assert_eq!(
        git_stdout(&repo, &["rev-list", "--count", "HEAD"]).trim(),
        "1"
    );
    let text = combined_output(&output);
    assert!(text.contains("Added 6 items to lnk"));
    assert!(text.contains("... and 1 more files"));
}

#[test]
fn duplicate_add_rejects_before_any_mutation() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".vimrc", "set number\n");

    let output = run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&file), path(&file)],
    );

    assert_failure(&output);
    assert_regular_file(&file, "set number\n");
    assert!(!repo.join(".vimrc").exists());
    assert!(!repo.join(".lnk").exists());
}

#[test]
fn recursive_add_collects_nested_files_and_skips_progress_in_non_tty() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    let config = home.join(".config/app");
    fs::create_dir_all(config.join("nested")).unwrap();
    // More than ten files, because fewer never show progress.
    let mut names = (0..11)
        .map(|number| format!("file{number:02}.toml"))
        .collect::<Vec<_>>();
    names.push("nested/b.toml".to_owned());
    for name in &names {
        fs::write(config.join(name), "data\n").unwrap();
    }

    let output = run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", "--recursive", path(&config)],
    );

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join(".lnk")).unwrap(),
        names
            .iter()
            .map(|name| format!(".config/app/{name}\n"))
            .collect::<String>()
    );
    let text = combined_output(&output);
    assert!(text.contains("Added 12 files recursively"));
    assert!(!text.contains("Processing"), "{text}");
}

#[test]
fn dry_run_lists_all_files_and_does_not_mutate() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let files = (0..6)
        .map(|index| write_file(&home, format!(".dry{index}"), "data\n"))
        .collect::<Vec<_>>();
    let mut args = vec!["--no-emoji", "add", "--dry-run"];
    args.extend(files.iter().map(|file| path(file)));

    let output = run_lnk_with_home(&repo, &home, &args);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("Would add 6 files"));
    assert!(text.contains(".dry0"));
    assert!(text.contains(".dry5"));
    assert!(!repo.join(".lnk").exists());
    assert!(
        !git_output(&repo, &["rev-parse", "--verify", "HEAD"])
            .status
            .success()
    );
    for file in files {
        assert_regular_file(&file, "data\n");
    }
}

#[test]
fn host_add_uses_host_index_and_storage() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    let file = write_file(&home, ".ssh/config", "Host work\n");

    let output = run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", "--host", "work", path(&file)],
    );

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join("work.lnk/.ssh/config")).unwrap(),
        "Host work\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join(".lnk.work")).unwrap(),
        ".ssh/config\n"
    );
    assert!(!repo.join(".lnk").exists());
    assert!(combined_output(&output).contains("host: work"));
}

#[test]
fn add_rolls_back_user_files_after_git_failure() {
    let root = TestDir::new("lnk-add-rm");
    let repo = root.join("broken-repo");
    let home = root.join("home");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&home).unwrap();
    let first = write_file(&home, ".first", "one\n");
    let second = write_file(&home, ".second", "two\n");

    let output = run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&first), path(&second)],
    );

    assert_failure(&output);
    assert_regular_file(&first, "one\n");
    assert_regular_file(&second, "two\n");
    assert!(!repo.join(".first").exists());
    assert!(!repo.join(".second").exists());
    assert_eq!(
        fs::read_to_string(repo.join(".lnk")).unwrap_or_default(),
        ""
    );
}

#[test]
fn normal_remove_restores_original_file_and_commits() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".bashrc", "export PATH\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&file)],
    ));

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "rm", path(&file)]);

    assert_success(&output);
    assert_regular_file(&file, "export PATH\n");
    assert!(!repo.join(".bashrc").exists());
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), "");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: removed .bashrc"
    );
    assert!(combined_output(&output).contains("Original file restored"));
}

#[test]
fn normal_remove_rolls_back_symlink_index_and_git_stage_after_commit_failure() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".rollback", "rollback\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&file)],
    ));
    install_failing_pre_commit_hook(&repo);

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "rm", path(&file)]);

    assert_failure(&output);
    assert_relative_symlink(&file);
    assert_eq!(fs::read_to_string(&file).unwrap(), "rollback\n");
    assert_eq!(
        fs::read_to_string(repo.join(".rollback")).unwrap(),
        "rollback\n"
    );
    assert_eq!(
        fs::read_to_string(repo.join(".lnk")).unwrap(),
        ".rollback\n"
    );
    assert_eq!(git_stdout(&repo, &["status", "--porcelain"]), "");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: added .rollback"
    );
}

#[test]
fn remove_refuses_unmanaged_paths_without_touching_user_file() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".plain", "plain\n");

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "rm", path(&file)]);

    assert_failure(&output);
    assert_regular_file(&file, "plain\n");
    assert!(combined_output(&output).contains("file is not managed by lnk"));
}

#[test]
fn remove_refuses_tracked_path_when_symlink_points_to_wrong_repo_file() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".bashrc", "right\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&file)],
    ));
    fs::write(repo.join(".other"), "wrong\n").unwrap();
    fs::remove_file(&file).unwrap();
    common::symlink_file("../lnk/.other", &file);

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "rm", path(&file)]);

    assert_failure(&output);
    assert_eq!(fs::read_to_string(repo.join(".bashrc")).unwrap(), "right\n");
    assert_eq!(fs::read_to_string(&file).unwrap(), "wrong\n");
    assert!(combined_output(&output).contains("file is not managed by lnk"));
}

#[test]
fn force_remove_cleans_tracking_when_symlink_is_absent() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let file = write_file(&home, ".gone", "gone\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&file)],
    ));
    fs::remove_file(&file).unwrap();

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "rm", "--force", path(&file)]);

    assert_success(&output);
    assert!(!file.exists());
    assert!(!repo.join(".gone").exists());
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), "");
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: force removed .gone"
    );
    assert!(combined_output(&output).contains("Tracking cleanup only"));
}

#[test]
fn host_remove_restores_host_file_and_cleans_host_storage_only() {
    let root = TestDir::new("lnk-add-rm");
    let repo = init_repo(&root);
    let home = root.join("home");
    let common_file = write_file(&home, ".bashrc", "common\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&common_file)],
    ));
    let file = write_file(&home, ".ssh/config", "Host work\n");
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", "--host", "work", path(&file)],
    ));

    let output = run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "rm", "--host", "work", path(&file)],
    );

    assert_success(&output);
    assert_regular_file(&file, "Host work\n");
    assert!(!repo.join("work.lnk/.ssh/config").exists());
    assert_eq!(fs::read_to_string(repo.join(".lnk.work")).unwrap(), "");
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".bashrc\n");
    assert_eq!(
        fs::read_to_string(repo.join(".bashrc")).unwrap(),
        "common\n"
    );
    assert_relative_symlink(&common_file);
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

fn add_args(files: &[std::path::PathBuf]) -> Vec<&str> {
    let mut args = vec!["--no-emoji", "add"];
    args.extend(files.iter().map(|file| path(file)));
    args
}

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn assert_relative_symlink(path: &Path) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(metadata.file_type().is_symlink());
    assert!(!fs::read_link(path).unwrap().is_absolute());
}

fn assert_regular_file(path: &Path, content: &str) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(!metadata.file_type().is_symlink());
    assert_eq!(fs::read_to_string(path).unwrap(), content);
}
