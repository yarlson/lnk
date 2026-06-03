use std::{fs, path::Path, time::Duration};

use super::{Git, GitTimeouts};
use crate::{error::ErrorKind, test_support::TestDir};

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
    assert!(git.is_lnk_repository());
}

#[test]
fn lnk_repository_detection_rejects_non_lnk_commit_subjects() {
    let repo = TestDir::new("lnk-git");
    let git = init_repo(repo.path());
    fs::write(repo.join(".lnk"), ".bashrc\n").unwrap();
    git.add(".lnk").unwrap();
    git.commit("lnk: added .bashrc").unwrap();

    assert!(git.is_lnk_repository());

    fs::write(repo.join("notes"), "manual").unwrap();
    git.add("notes").unwrap();
    git.commit("manual change").unwrap();

    assert!(!git.is_lnk_repository());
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
    assert!(git.diff(false).unwrap().contains("-one"));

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

    git.remove("--profile").unwrap();
    git.commit("lnk: removed --profile").unwrap();
    assert_eq!(git.commits().unwrap()[0], "lnk: removed --profile");
}

#[test]
fn clone_treats_dash_prefixed_url_as_repo_argument() {
    let parent = TestDir::new("lnk-git");
    let source = parent.join("-source");
    let dest = parent.join("dest");
    init_repo(&source);

    Git::new(&dest).clone_repo("-source").unwrap();

    assert!(dest.join(".git").exists());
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
