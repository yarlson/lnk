//! How lnk drives git: remotes, conflicts, adoption and raw output.
mod common;

use std::{fs, path::PathBuf};

use common::{Sandbox, git, git_stdout};

fn bare_remote(sandbox: &Sandbox, name: &str) -> PathBuf {
    let remote = sandbox.root.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "--initial-branch=main"]);
    git(
        &sandbox.repo,
        &["remote", "add", name, remote.to_str().unwrap()],
    );
    remote
}

fn commit_file(repo: &std::path::Path, name: &str, content: &str) {
    fs::write(repo.join(name), content).unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-m", "lnk: change"]);
}

fn other_clone(sandbox: &Sandbox, remote: &std::path::Path) -> PathBuf {
    let other = sandbox.root.join("other");
    git(
        &sandbox.home,
        &["clone", remote.to_str().unwrap(), other.to_str().unwrap()],
    );
    common::configure_git(&other);
    other
}

#[test]
fn pull_shows_conflict_details_and_push_refuses_to_commit_them() {
    let sandbox = Sandbox::new("lnk-git");
    let remote = bare_remote(&sandbox, "origin");
    git(&sandbox.repo, &["config", "pull.rebase", "false"]);
    commit_file(&sandbox.repo, ".vimrc", "base\n");
    git(&sandbox.repo, &["push", "-u", "origin", "main"]);
    let other = other_clone(&sandbox, &remote);
    commit_file(&other, ".vimrc", "theirs\n");
    git(&other, &["push"]);
    commit_file(&sandbox.repo, ".vimrc", "ours\n");

    let pull = sandbox.fail(&["pull"]);
    assert!(pull.contains("CONFLICT"), "{pull}");

    let push = sandbox.fail(&["push"]);
    assert!(push.contains("unresolved merge conflicts"), "{push}");
    assert!(
        git_stdout(&sandbox.repo, &["ls-files", "-u"]).contains(".vimrc"),
        "push staged the conflict markers"
    );
}

#[test]
fn works_with_a_remote_that_is_not_named_origin() {
    let sandbox = Sandbox::new("lnk-git");
    let remote = bare_remote(&sandbox, "backup");
    commit_file(&sandbox.repo, ".lnk", "");

    let status = sandbox.ok(&["--no-emoji", "status"]);
    assert!(status.contains("backup/main"), "{status}");
    sandbox.ok(&["push"]);
    let other = other_clone(&sandbox, &remote);
    commit_file(&other, "new", "remote\n");
    git(&other, &["push"]);
    sandbox.ok(&["pull"]);

    assert_eq!(
        fs::read_to_string(sandbox.repo.join("new")).unwrap(),
        "remote\n"
    );
}

#[test]
fn pull_works_on_a_fresh_repository_without_an_upstream() {
    let sandbox = Sandbox::new("lnk-git");
    let seed = common::seed_repo(&sandbox.root, "seed", &[("file", "data\n")]);
    git(
        &sandbox.repo,
        &["remote", "add", "origin", seed.to_str().unwrap()],
    );

    sandbox.ok(&["pull"]);

    assert_eq!(
        fs::read_to_string(sandbox.repo.join("file")).unwrap(),
        "data\n"
    );
}

#[test]
fn status_is_never_behind_without_an_upstream() {
    let sandbox = Sandbox::new("lnk-git");
    let remote = bare_remote(&sandbox, "origin");
    commit_file(&sandbox.repo, ".lnk", "");
    git(&sandbox.repo, &["push", "origin", "main"]);
    let other = other_clone(&sandbox, &remote);
    commit_file(&other, "new", "remote\n");
    git(&other, &["push"]);
    git(&sandbox.repo, &["fetch", "origin"]);

    let status = sandbox.ok(&["--no-emoji", "status"]);

    assert!(!status.contains("behind"), "{status}");
}

#[test]
fn init_adopts_a_repository_with_custom_commit_messages() {
    let sandbox = Sandbox::new("lnk-git");
    fs::write(sandbox.repo.join(".lnk.work"), ".vimrc\n").unwrap();
    git(&sandbox.repo, &["add", "-A"]);
    git(&sandbox.repo, &["commit", "-m", "updated vim config"]);

    let text = sandbox.ok(&["--no-emoji", "init"]);

    assert!(text.contains("Existing lnk repository adopted"), "{text}");
}

#[test]
fn push_reports_a_commit_only_when_it_made_one() {
    let sandbox = Sandbox::new("lnk-git");
    bare_remote(&sandbox, "origin");
    commit_file(&sandbox.repo, ".lnk", "");

    let clean = sandbox.ok(&["--no-emoji", "push", "nothing to say"]);
    assert!(!clean.contains("Commit:"), "{clean}");

    fs::write(sandbox.repo.join("new"), "data\n").unwrap();
    let dirty = sandbox.ok(&["--no-emoji", "push", "with a change"]);
    assert!(dirty.contains("Commit: with a change"), "{dirty}");
}

#[test]
fn diff_writes_non_utf8_content_unchanged() {
    let sandbox = Sandbox::new("lnk-git");
    fs::write(sandbox.repo.join("latin1"), b"caf\xe9\n").unwrap();
    git(&sandbox.repo, &["add", "-A"]);
    git(&sandbox.repo, &["commit", "-m", "lnk: seed"]);
    fs::write(sandbox.repo.join("latin1"), b"th\xe9\n").unwrap();

    let output = sandbox.lnk(&["diff"]);

    common::assert_success(&output);
    assert!(
        output
            .stdout
            .windows(5)
            .any(|window| window == b"+th\xe9\n"),
        "bytes were altered"
    );
}

#[test]
fn diff_includes_staged_changes_with_and_without_head() {
    let sandbox = Sandbox::new("lnk-git");

    // Unborn repository with a staged file.
    fs::write(sandbox.repo.join(".bashrc"), "initial\n").unwrap();
    git(&sandbox.repo, &["add", ".bashrc"]);
    let unborn_diff = sandbox.ok(&["--no-emoji", "diff"]);
    assert!(unborn_diff.contains("+initial"), "{unborn_diff}");
    assert!(!sandbox.lnk(&["--quiet", "diff"]).status.success());

    // Committed repository with a staged modification.
    git(&sandbox.repo, &["commit", "-m", "lnk: seed"]);
    fs::write(sandbox.repo.join(".bashrc"), "updated\n").unwrap();
    git(&sandbox.repo, &["add", ".bashrc"]);
    let staged_diff = sandbox.ok(&["--no-emoji", "diff"]);
    assert!(staged_diff.contains("+updated"), "{staged_diff}");
    assert!(!sandbox.lnk(&["--quiet", "diff"]).status.success());
}
