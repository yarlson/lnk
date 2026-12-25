mod common;

use std::{fs, path::Path};

use common::{
    Sandbox, TestDir, assert_failure, assert_success, combined_output, git, git_stdout, run_lnk,
    run_lnk_with_home, seed_repo,
};

#[test]
fn status_reports_no_remote_and_dirty_state() {
    let root = TestDir::new("lnk-sync");
    let repo = root.join("lnk");
    assert_success(&run_lnk(&repo, &["--no-emoji", "init"]));
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();

    let output = run_lnk(&repo, &["--no-emoji", "status"]);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("Repository has uncommitted changes"));
    assert!(text.contains("No remote configured"));
    assert!(text.contains("git remote add origin <url>"));
}

#[test]
fn status_reports_ahead_and_behind_counts_with_remote_tracking_branch() {
    let root = TestDir::new("lnk-sync");
    let remote = root.join("remote.git");
    let repo = root.join("lnk");
    let other = root.join("other");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&other).unwrap();
    git(&remote, &["init", "--bare", "--initial-branch=main"]);
    git(&repo, &["init", "-b", "main"]);
    configure_git(&repo);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "lnk: seed"]);
    git(&repo, &["push", "-u", "origin", "main"]);

    fs::write(repo.join(".vimrc"), "set number\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "lnk: local"]);

    git(
        &root.join("."),
        &["clone", remote.to_str().unwrap(), "other"],
    );
    configure_git(&other);
    fs::write(other.join(".gitconfig"), "[user]\n").unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-m", "lnk: remote"]);
    git(&other, &["push"]);
    git(&repo, &["fetch", "origin"]);

    let output = run_lnk(&repo, &["--no-emoji", "status"]);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("1 commit ahead"));
    assert!(text.contains("1 commit behind"));
    assert!(text.contains("lnk pull"));
}

#[test]
fn status_reports_dirty_repo_with_remote_guidance() {
    let root = TestDir::new("lnk-sync");
    let repo = root.join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    configure_git(&repo);
    git(
        &repo,
        &["remote", "add", "origin", "https://example.invalid/lnk.git"],
    );
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "lnk: seed"]);
    fs::write(repo.join(".bashrc"), "dirty\n").unwrap();

    let output = run_lnk(&repo, &["--no-emoji", "status"]);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("Repository has uncommitted changes"));
    assert!(text.contains("Remote: origin/main"));
    assert!(text.contains("lnk push"));
}

#[test]
fn diff_prints_patch_respects_colors_and_quiet_exit_codes() {
    let root = TestDir::new("lnk-sync");
    let repo = root.join("lnk");
    assert_success(&run_lnk(&repo, &["--no-emoji", "init"]));
    configure_git(&repo);
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    fs::write(repo.join(".bashrc"), "PATH=/bin\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-m", "lnk: seed"]);

    let clean = run_lnk(&repo, &["--no-emoji", "--quiet", "diff"]);
    assert_success(&clean);
    assert!(combined_output(&clean).is_empty());

    fs::write(repo.join(".bashrc"), "PATH=/bin\nEDITOR=vim\n").unwrap();

    let plain = run_lnk(&repo, &["--no-emoji", "--colors", "never", "diff"]);
    assert_success(&plain);
    let plain_text = combined_output(&plain);
    assert!(plain_text.contains("EDITOR=vim"));
    assert!(!plain_text.contains("\x1b["));

    let colored = run_lnk(&repo, &["--no-emoji", "--colors", "always", "diff"]);
    assert_success(&colored);
    assert!(combined_output(&colored).contains("\x1b["));

    let quiet = run_lnk(&repo, &["--no-emoji", "--quiet", "diff"]);
    assert_failure(&quiet);
    assert!(combined_output(&quiet).is_empty());
}

#[test]
fn push_commits_dirty_changes_and_pushes_clean_existing_commit() {
    let root = TestDir::new("lnk-sync");
    let dirty_remote = root.join("dirty.git");
    let dirty_repo = root.join("dirty");
    fs::create_dir_all(&dirty_remote).unwrap();
    git(&dirty_remote, &["init", "--bare", "--initial-branch=main"]);
    assert_success(&run_lnk(&dirty_repo, &["--no-emoji", "init"]));
    git(
        &dirty_repo,
        &["remote", "add", "origin", dirty_remote.to_str().unwrap()],
    );
    fs::write(dirty_repo.join(".lnk"), ".bashrc\n").unwrap();

    let dirty_push = run_lnk(&dirty_repo, &["--no-emoji", "push"]);

    assert_success(&dirty_push);
    assert!(combined_output(&dirty_push).contains("Successfully pushed changes"));
    assert_eq!(
        git_stdout(&dirty_remote, &["log", "--format=%s", "-1", "main"]).trim(),
        "lnk: sync configuration files"
    );

    let clean_remote = root.join("clean.git");
    let clean_repo = root.join("clean");
    fs::create_dir_all(&clean_remote).unwrap();
    git(&clean_remote, &["init", "--bare", "--initial-branch=main"]);
    fs::create_dir_all(&clean_repo).unwrap();
    git(&clean_repo, &["init", "-b", "main"]);
    configure_git(&clean_repo);
    git(
        &clean_repo,
        &["remote", "add", "origin", clean_remote.to_str().unwrap()],
    );
    fs::write(clean_repo.join(".lnk"), ".vimrc\n").unwrap();
    git(&clean_repo, &["add", "-A"]);
    git(&clean_repo, &["commit", "-m", "lnk: seed"]);

    let clean_push = run_lnk(&clean_repo, &["--no-emoji", "push", "custom message"]);

    assert_success(&clean_push);
    assert_eq!(
        git_stdout(&clean_remote, &["log", "--format=%s", "-1", "main"]).trim(),
        "lnk: seed"
    );
}

#[test]
fn pull_restores_symlinks_backs_up_real_files_and_replaces_stale_symlinks() {
    let root = TestDir::new("lnk-sync");
    let remote = seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n.vimrc\n.config/app\n"),
            (".bashrc", "repo bash\n"),
            (".vimrc", "repo vim\n"),
            (".config/app", "repo app\n"),
        ],
    );
    let repo = root.join("lnk");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join(".vimrc"), "user vim\n").unwrap();
    fs::write(root.join("old-target"), "old\n").unwrap();
    common::symlink_file(root.join("old-target"), home.join(".bashrc"));

    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &[
            "--no-emoji",
            "init",
            "-r",
            remote.to_str().unwrap(),
            "--no-bootstrap",
        ],
    ));

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "pull"]);

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("Restored 3 symlinks"));
    assert!(text.contains("Backed up 1 existing file"));
    assert_eq!(
        fs::read_to_string(home.join(".bashrc")).unwrap(),
        "repo bash\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".vimrc")).unwrap(),
        "repo vim\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".vimrc.lnk-backup")).unwrap(),
        "user vim\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".config/app")).unwrap(),
        "repo app\n"
    );
}

#[test]
fn pull_refuses_to_overwrite_existing_backup_file() {
    let root = TestDir::new("lnk-sync");
    let remote = seed_repo(
        &root,
        "remote",
        &[(".lnk", ".vimrc\n"), (".vimrc", "repo vim\n")],
    );
    let repo = root.join("lnk");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join(".vimrc"), "current vim\n").unwrap();
    fs::write(home.join(".vimrc.lnk-backup"), "old backup\n").unwrap();
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &[
            "--no-emoji",
            "init",
            "-r",
            remote.to_str().unwrap(),
            "--no-bootstrap",
        ],
    ));

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "pull"]);

    assert_failure(&output);
    let text = combined_output(&output);
    assert!(text.contains("backup path already exists"));
    assert_eq!(
        fs::read_to_string(home.join(".vimrc")).unwrap(),
        "current vim\n"
    );
    assert_eq!(
        fs::read_to_string(home.join(".vimrc.lnk-backup")).unwrap(),
        "old backup\n"
    );
}

#[test]
fn pull_host_restores_only_host_specific_items() {
    let root = TestDir::new("lnk-sync");
    let remote = seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n"),
            (".bashrc", "common\n"),
            (".lnk.work", ".zshrc\n"),
            ("work.lnk/.zshrc", "host\n"),
        ],
    );
    let repo = root.join("lnk");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &[
            "--no-emoji",
            "init",
            "-r",
            remote.to_str().unwrap(),
            "--no-bootstrap",
        ],
    ));

    let output = run_lnk_with_home(&repo, &home, &["--no-emoji", "pull", "--host", "work"]);

    assert_success(&output);
    assert!(combined_output(&output).contains("host: work"));
    assert_eq!(fs::read_to_string(home.join(".zshrc")).unwrap(), "host\n");
    assert!(!home.join(".bashrc").exists());
}

#[test]
fn list_supports_default_host_and_all_modes() {
    let root = TestDir::new("lnk-sync");
    let repo = root.join("lnk");
    assert_success(&run_lnk(&repo, &["--no-emoji", "init"]));
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    fs::write(repo.join(".lnk.work"), ".zshrc\n").unwrap();
    fs::write(repo.join(".lnk.laptop"), ".gitconfig\n").unwrap();

    let common = run_lnk(&repo, &["--no-emoji", "list"]);
    assert_success(&common);
    let common_text = combined_output(&common);
    assert!(common_text.contains("Files managed by lnk (common)"));
    assert!(common_text.contains(".bashrc"));
    assert!(!common_text.contains(".zshrc"));

    let host = run_lnk(&repo, &["--no-emoji", "list", "--host", "work"]);
    assert_success(&host);
    let host_text = combined_output(&host);
    assert!(host_text.contains("host: work"));
    assert!(host_text.contains(".zshrc"));
    assert!(!host_text.contains(".bashrc"));

    let all = run_lnk(&repo, &["--no-emoji", "list", "--all"]);
    assert_success(&all);
    let all_text = combined_output(&all);
    assert!(all_text.contains("Common configuration"));
    assert!(all_text.contains("Host: laptop"));
    assert!(all_text.contains("Host: work"));
    assert!(all_text.contains("lnk pull --host laptop"));
    assert!(all_text.contains("lnk pull --host work"));
}

#[test]
fn host_argument_rejects_path_separators() {
    let root = TestDir::new("lnk-sync");
    let repo = root.join("lnk");
    assert_success(&run_lnk(&repo, &["--no-emoji", "init"]));

    let output = run_lnk(&repo, &["--no-emoji", "list", "--host", "../work"]);

    assert_failure(&output);
    assert!(combined_output(&output).contains("hostname must not contain path separators"));
}

fn configure_git(repo: &Path) {
    git(repo, &["config", "user.name", "Lnk Test"]);
    git(repo, &["config", "user.email", "lnk@test.invalid"]);
}

/// Tracks `entries` in `index`, with one stored file each, and pushes them.
fn sandbox_with_remote(tracked: &[(&str, &str, &[&str])]) -> Sandbox {
    let sandbox = Sandbox::new("lnk-sync");
    for (index, storage, entries) in tracked {
        for entry in *entries {
            common::write_file(&sandbox.repo.join(storage), entry, "stored\n");
        }
        fs::write(sandbox.repo.join(index), entries.join("\n") + "\n").unwrap();
    }
    git(&sandbox.repo, &["add", "-A"]);
    git(&sandbox.repo, &["commit", "-m", "lnk: seed"]);
    common::push_to_new_remote(&sandbox.root, &sandbox.repo);
    sandbox
}

#[test]
fn pull_and_doctor_do_not_write_outside_home_but_restore_the_rest() {
    let sandbox = sandbox_with_remote(&[(".lnk", ".", &["out/file", ".vimrc"])]);
    let external = sandbox.root.join("external");
    let precious = common::write_file(&external, "file", "precious\n");
    common::symlink_dir(&external, sandbox.home_path("out"));

    let text = sandbox.ok(&["--no-emoji", "pull"]);
    assert!(text.contains("Refused to restore"), "{text}");
    assert!(text.contains("Restored 1 symlink"), "{text}");
    sandbox.fail(&["doctor"]);

    assert!(common::is_symlink(&sandbox.home_path(".vimrc")));
    common::assert_regular_file(&precious, "precious\n");
    assert_eq!(fs::read_dir(&external).unwrap().count(), 1);
}

#[test]
fn pull_and_doctor_do_not_write_through_a_link_from_the_repository() {
    let sandbox = sandbox_with_remote(&[
        (".lnk", ".", &[".vimrc"]),
        (".lnk.work", "work.lnk", &["trick/config"]),
    ]);
    // Both files are inside home, so only the way to them is wrong.
    let precious = sandbox.write(".ssh/config", "precious\n");
    common::symlink_dir(sandbox.home_path(".ssh"), sandbox.repo.join("trick"));
    common::symlink_dir(sandbox.repo.join("trick"), sandbox.home_path("trick"));

    let text = sandbox.ok(&["--no-emoji", "pull", "--host", "work"]);
    assert!(text.contains("Refused to restore"), "{text}");
    sandbox.fail(&["doctor", "--host", "work"]);

    common::assert_regular_file(&precious, "precious\n");
    assert!(!sandbox.home_path(".ssh/config.lnk-backup").exists());
}

#[test]
fn pull_and_doctor_do_not_link_to_files_outside_storage() {
    let sandbox = sandbox_with_remote(&[(".lnk", ".", &[".vimrc"])]);
    common::write_file(&sandbox.root.join("external"), "file", "outside\n");
    common::symlink_dir(sandbox.root.join("external"), sandbox.repo.join("out"));
    common::symlink_dir(".git", sandbox.repo.join("meta"));
    fs::write(
        sandbox.repo.join(".lnk"),
        "../escape\n.vimrc\nmeta/config\nout/file\n",
    )
    .unwrap();

    let text = sandbox.ok(&["--no-emoji", "pull"]);
    for refused in ["../escape", "meta/config", "out/file"] {
        assert!(text.contains(&format!("      {refused}\n")), "{text}");
    }
    // One bad entry does not stop the others.
    assert!(common::is_symlink(&sandbox.home_path(".vimrc")));

    sandbox.fail(&["doctor"]);
    assert_eq!(sandbox.index(".lnk"), ".vimrc\nmeta/config\nout/file\n");
    for path in ["meta", "out"] {
        assert!(!sandbox.home_path(path).exists(), "{path}");
    }
}
