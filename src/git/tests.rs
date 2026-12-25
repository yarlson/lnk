use std::{ffi::OsStr, fs, path::Path, process::Command, time::Duration};

use super::{DiffColor, Git, GitTimeouts, command};
use crate::{error::ErrorKind, fs::EntryKind, test_support::TestDir};

fn init_repo(path: &Path) -> Git {
    fs::create_dir_all(path).unwrap();
    let git = Git::new(path);
    git.init().unwrap();
    git
}

#[test]
fn init_creates_main_branch_repository() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());

    assert!(git.is_git_repository());
    assert!(git.is_lnk_repository().unwrap());
}

#[test]
fn lnk_repository_detection_uses_commit_subjects_without_an_index() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());
    fs::write(repo.join(".bashrc"), "one\n").unwrap();
    git.add(".bashrc").unwrap();
    git.commit("lnk: added .bashrc").unwrap();

    assert!(git.is_lnk_repository().unwrap());

    fs::write(repo.join("notes"), "manual").unwrap();
    git.add("notes").unwrap();
    git.commit("manual change").unwrap();

    assert!(!git.is_lnk_repository().unwrap());
}

#[test]
fn lnk_repository_detection_accepts_any_index_file_despite_custom_commits() {
    for index in [".lnk", ".lnk.work"] {
        let repo = TestDir::new("lnk-git");
        let git = init_repo(repo.path());
        fs::write(repo.join(index), ".bashrc\n").unwrap();
        git.add(index).unwrap();
        git.commit("updated vim config").unwrap();

        assert!(git.is_lnk_repository().unwrap(), "{index}");
    }
}

#[test]
fn unreadable_git_directory_is_an_error_not_an_unborn_branch() {
    let repo = TestDir::new("lnk-git");
    fs::create_dir(repo.join(".git")).unwrap();

    assert!(Git::new(repo.path()).commits().is_err());
}

#[cfg(unix)]
#[test]
fn timeout_returns_even_when_a_grandchild_holds_the_pipes() {
    let repo = TestDir::new("lnk-git");
    init_repo(repo.path());
    let timeouts = GitTimeouts {
        short: Duration::from_millis(300),
        long: Duration::from_millis(300),
    };
    let started = std::time::Instant::now();

    let err = command::run_git_raw(
        repo.path(),
        timeouts,
        command::TimeoutKind::Short,
        &["-c", "alias.stall=!sleep 8", "stall"],
    )
    .unwrap_err();

    assert_eq!(err.kind(), &ErrorKind::GitTimeout);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn git_prompts_are_disabled_only_without_a_terminal() {
    let disabled = (OsStr::new("GIT_TERMINAL_PROMPT"), Some(OsStr::new("0")));

    let mut without_terminal = Command::new("git");
    command::set_terminal_prompt(&mut without_terminal, false);
    assert_eq!(without_terminal.get_envs().collect::<Vec<_>>(), [disabled]);

    // No override and no removal, so git inherits what the user exported.
    let mut with_terminal = Command::new("git");
    command::set_terminal_prompt(&mut with_terminal, true);
    assert_eq!(with_terminal.get_envs().count(), 0);
}

#[test]
fn add_remote_is_idempotent_for_same_url() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());

    git.add_remote("origin", "https://example.test/dotfiles.git")
        .unwrap();
    git.add_remote("origin", "https://example.test/dotfiles.git")
        .unwrap();

    let err = git
        .add_remote("origin", "https://example.test/other.git")
        .unwrap_err();
    assert_eq!(err.kind(), &ErrorKind::Git);

    let err = git
        .add_remote("-upload-pack=/tmp/helper", "https://example.test/evil.git")
        .unwrap_err();
    assert_eq!(err.kind(), &ErrorKind::Git);
    assert_eq!(
        err.suggestion(),
        Some("use a non-empty remote name that does not start with '-'")
    );
}

#[test]
fn remote_info_uses_origin_then_first_configured_remote() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());

    let err = git.remote_info().unwrap_err();
    assert_eq!(err.kind(), &ErrorKind::NoRemote);

    git.add_remote("backup", "https://example.test/backup.git")
        .unwrap();
    assert_eq!(
        git.remote_info().unwrap(),
        "https://example.test/backup.git"
    );

    git.add_remote("origin", "https://example.test/origin.git")
        .unwrap();
    assert_eq!(
        git.remote_info().unwrap(),
        "https://example.test/origin.git"
    );
}

#[test]
fn status_diff_add_and_commit_use_real_git_repo() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());
    fs::write(repo.join(".bashrc"), "one\n").unwrap();

    assert!(git.has_changes().unwrap());
    git.add(".bashrc").unwrap();
    git.commit("lnk: added .bashrc").unwrap();

    let clean = git.status().unwrap();
    assert_eq!(clean.ahead, 1);
    assert_eq!(clean.behind, 0);
    assert_eq!(clean.remote, "");
    assert!(!clean.dirty);

    fs::write(repo.join(".bashrc"), "two\n").unwrap();

    assert!(git.has_diff().unwrap());
    let patch = git.diff(DiffColor::Never).unwrap();
    assert!(String::from_utf8_lossy(&patch).contains("-one"));

    let dirty = git.status().unwrap();
    assert_eq!(dirty.ahead, 1);
    assert!(dirty.dirty);
}

#[test]
fn status_reports_zero_ahead_when_tracking_remote_is_current() {
    let parent = TestDir::new("lnk-git");
    let source = parent.join("source");
    let clone = parent.join("clone");
    let source_git = init_repo(&source);
    fs::write(source.join(".lnk"), ".bashrc\n").unwrap();
    source_git.add(".lnk").unwrap();
    source_git.commit("lnk: added .bashrc").unwrap();

    Git::new(&clone)
        .clone_repo(source.to_str().unwrap())
        .unwrap();

    let status = Git::new(&clone).status().unwrap();
    assert_eq!(status.ahead, 0);
    assert_eq!(status.behind, 0);
    assert_eq!(status.remote, "origin/main");
    assert!(!status.dirty);
}

#[test]
fn add_and_remove_treat_dash_prefixed_names_as_paths() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());
    fs::write(repo.join("--profile"), "dash\n").unwrap();

    git.add("--profile").unwrap();
    git.commit("lnk: added --profile").unwrap();
    assert_eq!(git.commits().unwrap(), vec!["lnk: added --profile"]);

    git.remove("--profile", EntryKind::File).unwrap();
    git.commit("lnk: removed --profile").unwrap();
    assert_eq!(git.commits().unwrap()[0], "lnk: removed --profile");
}

#[test]
fn timeout_error_mapping_is_injectable() {
    let repo = TestDir::new("lnk-git");
    let git = Git::with_timeouts(
        repo.path(),
        GitTimeouts {
            short: Duration::ZERO,
            long: Duration::ZERO,
        },
    );

    let err = git.has_changes().unwrap_err();

    assert_eq!(err.kind(), &ErrorKind::GitTimeout);
}

#[cfg(unix)]
#[test]
fn a_finished_command_is_not_held_up_by_a_background_process() {
    let repo = TestDir::new("lnk-git");
    init_repo(repo.path());
    let timeouts = GitTimeouts {
        short: Duration::from_secs(1),
        long: Duration::from_secs(1),
    };
    let started = std::time::Instant::now();

    let output = command::run_git_raw(
        repo.path(),
        timeouts,
        command::TimeoutKind::Short,
        &["-c", "alias.leave=!echo done; sleep 8 &", "leave"],
    )
    .unwrap();

    assert!(output.status.success());
    assert_eq!(output.stdout_text(), "done\n");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn remote_urls_that_start_with_a_dash_are_not_options() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());

    git.add_remote("origin", "-dotfiles").unwrap();

    assert_eq!(git.remote_info().unwrap(), "-dotfiles");
}

#[test]
fn an_index_file_does_not_make_an_unreadable_git_directory_a_repository() {
    let repo = TestDir::new("lnk-git");
    fs::create_dir(repo.join(".git")).unwrap();
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();

    assert!(Git::new(repo.path()).is_lnk_repository().is_err());
}
