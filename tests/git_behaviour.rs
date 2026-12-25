//! How lnk drives git: remotes, conflicts, adoption and raw output.
mod common;

use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    thread,
};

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
    assert_eq!(
        git_stdout(&sandbox.repo, &["log", "-1", "--format=%s"]).trim(),
        "with a change"
    );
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

#[test]
fn ignores_git_variables_that_point_at_another_repository() {
    let sandbox = Sandbox::new("lnk-git");
    sandbox.write(".vimrc", "data\n");
    let nowhere = sandbox.root.join("nowhere");

    for args in [&["add", ".vimrc"][..], &["status"]] {
        let mut command = sandbox.command(args);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        ] {
            command.env(name, &nowhere);
        }
        command.env("GIT_NAMESPACE", "other");
        common::assert_success(&command.output().unwrap());
    }

    assert_eq!(
        git_stdout(&sandbox.repo, &["ls-tree", "--name-only", "HEAD"]),
        ".lnk\n.vimrc\n"
    );
    assert_eq!(sandbox.status(), "");
    assert!(!nowhere.exists());
}

#[test]
fn push_without_a_remote_makes_no_commit() {
    let sandbox = Sandbox::new("lnk-git");
    commit_file(&sandbox.repo, ".lnk", "");
    fs::write(sandbox.repo.join("new"), "data\n").unwrap();

    let text = sandbox.fail(&["push"]);

    assert!(text.contains("failed to push changes"), "{text}");
    assert!(
        text.contains("no remote repository is configured"),
        "{text}"
    );
    assert_eq!(common::commit_count(&sandbox.repo), 1);
    assert_eq!(sandbox.status(), "?? new\n");
}

#[test]
fn push_refuses_during_a_rebase_and_works_after_it() {
    let sandbox = Sandbox::new("lnk-git");
    commit_file(&sandbox.repo, ".vimrc", "base\n");
    let remote = common::push_to_new_remote(&sandbox.root, &sandbox.repo);
    let other = other_clone(&sandbox, &remote);
    commit_file(&other, ".vimrc", "theirs\n");
    git(&other, &["push"]);
    commit_file(&sandbox.repo, ".vimrc", "ours\n");
    git(&sandbox.repo, &["config", "pull.rebase", "true"]);
    sandbox.fail(&["pull"]);
    fs::write(sandbox.repo.join(".vimrc"), "resolved\n").unwrap();
    git(&sandbox.repo, &["add", ".vimrc"]);
    let head = git_stdout(&sandbox.repo, &["rev-parse", "HEAD"]);

    let text = sandbox.fail(&["push"]);

    assert!(text.contains("a rebase is in progress"), "{text}");
    assert_eq!(git_stdout(&sandbox.repo, &["rev-parse", "HEAD"]), head);

    // Git keeps `REBASE_HEAD` after this, which must not block later pushes.
    git(
        &sandbox.repo,
        &["-c", "core.editor=true", "rebase", "--continue"],
    );
    sandbox.ok(&["push"]);
    assert_eq!(git_stdout(&remote, &["show", "main:.vimrc"]), "resolved\n");
}

#[test]
fn push_refuses_during_a_cherry_pick_and_a_revert() {
    let sandbox = Sandbox::new("lnk-git");
    commit_file(&sandbox.repo, ".vimrc", "base\n");
    common::push_to_new_remote(&sandbox.root, &sandbox.repo);
    git(&sandbox.repo, &["checkout", "-b", "side"]);
    commit_file(&sandbox.repo, ".vimrc", "side\n");
    git(&sandbox.repo, &["checkout", "main"]);
    commit_file(&sandbox.repo, ".vimrc", "main\n");
    commit_file(&sandbox.repo, ".vimrc", "newer\n");

    for (operation, commit) in [("cherry-pick", "side"), ("revert", "HEAD~1")] {
        assert!(
            !common::git_output(&sandbox.repo, &[operation, commit])
                .status
                .success()
        );
        fs::write(sandbox.repo.join(".vimrc"), "resolved\n").unwrap();
        git(&sandbox.repo, &["add", ".vimrc"]);
        let head = git_stdout(&sandbox.repo, &["rev-parse", "HEAD"]);

        let text = sandbox.fail(&["push"]);

        assert!(
            text.contains(&format!("a {operation} is in progress")),
            "{text}"
        );
        assert_eq!(git_stdout(&sandbox.repo, &["rev-parse", "HEAD"]), head);
        git(&sandbox.repo, &[operation, "--abort"]);
    }
    sandbox.ok(&["push"]);
}

#[test]
fn init_without_a_terminal_fails_instead_of_asking_for_credentials() {
    let sandbox = Sandbox::new("lnk-git");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/dotfiles.git", server.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"lnk\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });

    let mut command = sandbox.command(&["init", "-r", &url, "--force"]);
    for name in ["GIT_ASKPASS", "SSH_ASKPASS", "GIT_CONFIG_GLOBAL"] {
        command.env_remove(name);
    }
    let output = command.env("NO_PROXY", "127.0.0.1").output().unwrap();

    common::assert_failure(&output);
    let text = common::combined_output(&output);
    assert!(text.contains("terminal prompts disabled"), "{text}");
}
