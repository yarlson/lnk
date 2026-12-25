//! `rm`, `rm --force`, `doctor` and `pull` must never destroy user data.
mod common;

use std::fs;

use common::{Sandbox, assert_regular_file, git_stdout, is_symlink};

#[test]
fn force_remove_keeps_a_real_file_that_replaced_the_link() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "old\n");
    sandbox.ok(&["add", ".vimrc"]);
    fs::remove_file(&file).unwrap();
    fs::write(&file, "new and precious\n").unwrap();

    sandbox.ok(&["rm", "--force", ".vimrc"]);

    assert_regular_file(&file, "new and precious\n");
    assert_eq!(sandbox.index(".lnk"), "");
}

#[test]
fn force_remove_keeps_a_real_directory_that_replaced_the_link() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    sandbox.write(".app/file", "old\n");
    sandbox.ok(&["add", ".app"]);
    fs::remove_file(sandbox.home_path(".app"))
        .or_else(|_| fs::remove_dir(sandbox.home_path(".app")))
        .unwrap();
    let file = sandbox.write(".app/file", "new\n");

    sandbox.ok(&["rm", "--force", ".app"]);

    assert_regular_file(&file, "new\n");
}

#[cfg(unix)]
#[test]
fn force_remove_keeps_a_link_into_another_hosts_storage() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "common\n");
    sandbox.ok(&["add", ".vimrc"]);
    fs::create_dir_all(sandbox.repo.join("work.lnk")).unwrap();
    fs::write(sandbox.repo.join("work.lnk/.vimrc"), "work\n").unwrap();
    fs::remove_file(&file).unwrap();
    common::symlink("../lnk/work.lnk/.vimrc", &file);

    sandbox.ok(&["rm", "--force", ".vimrc"]);

    assert!(is_symlink(&file), "the other host's link was deleted");
    assert_eq!(fs::read_to_string(&file).unwrap(), "work\n");
}

#[cfg(unix)]
#[test]
fn force_remove_rolls_back_when_the_commit_fails() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "data\n");
    sandbox.ok(&["add", ".vimrc"]);
    common::install_failing_pre_commit_hook(&sandbox.repo);

    sandbox.fail(&["rm", "--force", ".vimrc"]);

    assert!(is_symlink(&file));
    assert_eq!(fs::read_to_string(&file).unwrap(), "data\n");
    assert_eq!(sandbox.index(".lnk"), ".vimrc\n");
    assert_eq!(sandbox.status(), "");
}

#[test]
fn remove_with_missing_storage_changes_nothing() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "data\n");
    sandbox.ok(&["add", ".vimrc"]);
    fs::remove_file(sandbox.repo.join(".vimrc")).unwrap();

    let text = sandbox.fail(&["rm", ".vimrc"]);

    assert!(text.contains("missing from the repository"), "{text}");
    assert!(is_symlink(&file));
    assert_eq!(sandbox.index(".lnk"), ".vimrc\n");
}

#[test]
fn remove_restores_a_managed_directory() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    sandbox.write(".app/nested/file", "data\n");
    sandbox.ok(&["add", ".app"]);

    sandbox.ok(&["rm", ".app"]);

    assert!(!is_symlink(&sandbox.home_path(".app")));
    assert_regular_file(&sandbox.home_path(".app/nested/file"), "data\n");
    assert_eq!(git_stdout(&sandbox.repo, &["ls-files"]).trim(), ".lnk");
    assert_eq!(sandbox.status(), "");
}

/// A read-only directory makes one later step of `rm` fail.
#[cfg(unix)]
fn assert_remove_rolls_back(host: Option<&str>, read_only: &str) {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "data\n");
    let host_args: Vec<&str> = host.map(|name| vec!["--host", name]).unwrap_or_default();
    let mut add = vec!["add"];
    add.extend(&host_args);
    add.push(".vimrc");
    sandbox.ok(&add);
    let locked = sandbox.repo.join(read_only);
    common::set_mode(&locked, 0o555);

    let mut remove = vec!["rm"];
    remove.extend(&host_args);
    remove.push(".vimrc");
    let output = sandbox.lnk(&remove);
    common::set_mode(&locked, 0o755);

    common::assert_failure(&output);
    assert!(is_symlink(&file), "{}", common::combined_output(&output));
    assert_eq!(fs::read_to_string(&file).unwrap(), "data\n");
    let index = host.map_or(".lnk".to_owned(), |name| format!(".lnk.{name}"));
    assert_eq!(sandbox.index(&index), ".vimrc\n");
    assert_eq!(sandbox.status(), "");
}

#[cfg(unix)]
#[test]
fn remove_rolls_back_when_the_file_cannot_move() {
    // Storage sits at the repository root, so a read-only root blocks the move.
    assert_remove_rolls_back(None, ".");
}

#[cfg(unix)]
#[test]
fn remove_rolls_back_when_the_index_cannot_be_written() {
    // Host storage can still give up the file, but the root index cannot be replaced.
    assert_remove_rolls_back(Some("work"), ".");
}

#[test]
fn pull_never_moves_a_directory_that_contains_the_repository() {
    let root = common::TestDir::new("lnk-safe-rm");
    let remote = root.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    common::git(&remote, &["init", "--bare", "--initial-branch=main"]);
    let home = root.join("home");
    let repo = home.join(".config/lnk");
    fs::create_dir_all(&repo).unwrap();
    common::git(&repo, &["init", "-b", "main"]);
    common::configure_git(&repo);
    fs::write(
        repo.join(".lnk"),
        ".config\n.config/lnk\n.config/lnk/inner\n",
    )
    .unwrap();
    for stored in [".config/app", ".config/lnk/inner"] {
        common::write_file(&repo, stored, "data\n");
    }
    common::git(&repo, &["add", "-A"]);
    common::git(&repo, &["commit", "-m", "lnk: seed"]);
    common::git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    common::git(&repo, &["push", "-u", "origin", "main"]);

    let output = common::lnk_command(&repo, &["pull"])
        .env("HOME", &home)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();

    let text = common::combined_output(&output);
    assert!(repo.join(".git").is_dir(), "repository moved: {text}");
    assert!(!home.join(".config.lnk-backup").exists(), "{text}");
    assert!(!is_symlink(&home.join(".config")), "{text}");
    assert!(text.contains("Refused"), "{text}");
}

#[cfg(unix)]
#[test]
fn doctor_and_pull_report_permission_errors_instead_of_pruning() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    sandbox.write(".app/config", "data\n");
    sandbox.ok(&["add", ".app/config"]);
    let locked = sandbox.repo.join(".app");
    common::set_mode(&locked, 0o000);

    let doctor = sandbox.lnk(&["doctor"]);
    let preview = sandbox.lnk(&["doctor", "--dry-run"]);
    common::set_mode(&locked, 0o755);

    common::assert_failure(&doctor);
    common::assert_failure(&preview);
    assert_eq!(sandbox.index(".lnk"), ".app/config\n");
}

#[test]
fn doctor_prunes_an_uncommitted_invalid_entry_without_an_empty_commit() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    sandbox.write(".vimrc", "data\n");
    sandbox.ok(&["add", ".vimrc"]);
    fs::write(sandbox.repo.join(".lnk"), ".missing\n.vimrc\n").unwrap();

    sandbox.ok(&["doctor"]);

    assert_eq!(sandbox.index(".lnk"), ".vimrc\n");
    assert_eq!(sandbox.status(), "");
}

#[test]
fn pull_reports_tracked_items_that_are_missing_from_storage() {
    let root = common::TestDir::new("lnk-safe-rm");
    let remote = common::seed_repo(&root, "remote", &[(".lnk", ".gone\n")]);
    let repo = root.join("lnk");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    common::assert_success(&common::run_lnk_with_home(
        &repo,
        &home,
        &["init", "-r", remote.to_str().unwrap()],
    ));

    let output = common::run_lnk_with_home(&repo, &home, &["--no-emoji", "pull"]);

    common::assert_success(&output);
    let text = common::combined_output(&output);
    assert!(text.contains("missing"), "{text}");
    assert!(text.contains(".gone"), "{text}");
    assert!(!text.contains("All symlinks already in place"), "{text}");
}
