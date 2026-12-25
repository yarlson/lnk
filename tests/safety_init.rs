//! `init -r` must never delete anything before the clone succeeds.
mod common;

use std::{fs, path::Path, process::Output};

use common::{TestDir, assert_failure, assert_success, combined_output, seed_repo};

fn lnk_in(cwd: &Path, lnk_home: &str, args: &[&str]) -> Output {
    common::lnk_command(Path::new(lnk_home), args)
        .current_dir(cwd)
        .env("HOME", cwd.join("home"))
        .env("PWD", cwd)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn refuses_to_replace_any_existing_content_without_force() {
    let root = TestDir::new("lnk-safe-init");
    let remote = seed_repo(&root, "remote", &[(".lnk", "")]);
    let remote = remote.to_str().unwrap();
    fs::create_dir_all(root.join("occupied")).unwrap();
    fs::write(root.join("occupied/notes.txt"), "precious").unwrap();
    fs::write(root.join("plain-file"), "precious").unwrap();

    for lnk_home in ["occupied", "plain-file"] {
        let output = lnk_in(&root.join("."), lnk_home, &["init", "-r", remote]);
        assert_failure(&output);
        assert!(combined_output(&output).contains("--force"));
    }

    assert_eq!(
        fs::read_to_string(root.join("occupied/notes.txt")).unwrap(),
        "precious"
    );
    assert_eq!(
        fs::read_to_string(root.join("plain-file")).unwrap(),
        "precious"
    );
}

#[test]
fn failed_clone_keeps_the_existing_directory() {
    let root = TestDir::new("lnk-safe-init");
    fs::create_dir_all(root.join("dot")).unwrap();
    fs::write(root.join("dot/.lnk"), ".vimrc\n").unwrap();

    let output = lnk_in(
        &root.join("."),
        "dot",
        &["init", "--force", "-r", "./does-not-exist"],
    );

    assert_failure(&output);
    assert_eq!(
        fs::read_to_string(root.join("dot/.lnk")).unwrap(),
        ".vimrc\n"
    );
    assert_eq!(entries(&root.join(".")), ["dot"]);
}

#[test]
fn resolves_relative_urls_and_repository_paths_against_the_caller_directory() {
    let root = TestDir::new("lnk-safe-init");
    seed_repo(&root, "remote.git", &[(".lnk", ".bashrc\n")]);

    let output = lnk_in(&root.join("."), "a/dot", &["init", "-r", "./remote.git"]);

    assert_success(&output);
    assert!(root.join("a/dot/.git").is_dir());
    assert!(!root.join("a/a").exists());
}

#[test]
fn force_replaces_the_directory_and_leaves_no_siblings() {
    let root = TestDir::new("lnk-safe-init");
    seed_repo(&root, "-source", &[(".lnk", ".bashrc\n")]);
    fs::create_dir_all(root.join("dot")).unwrap();
    fs::write(root.join("dot/stale"), "old").unwrap();

    let output = lnk_in(
        &root.join("."),
        "dot",
        &["init", "--force", "--remote=-source"],
    );

    assert_success(&output);
    assert!(!root.join("dot/stale").exists());
    assert_eq!(
        fs::read_to_string(root.join("dot/.lnk")).unwrap(),
        ".bashrc\n"
    );
    assert_eq!(entries(&root.join(".")), ["-source", "dot"]);
}

#[test]
fn refuses_to_replace_the_home_directory() {
    let root = TestDir::new("lnk-safe-init");
    let remote = seed_repo(&root, "remote", &[(".lnk", "")]);
    fs::create_dir_all(root.join("home")).unwrap();
    fs::write(root.join("home/precious"), "data").unwrap();

    let output = lnk_in(
        &root.join("."),
        root.join("home").to_str().unwrap(),
        &["init", "--force", "-r", remote.to_str().unwrap()],
    );

    assert_failure(&output);
    assert_eq!(
        fs::read_to_string(root.join("home/precious")).unwrap(),
        "data"
    );
}

#[test]
fn refuses_to_replace_a_directory_that_holds_a_symlinked_home() {
    let root = TestDir::new("lnk-safe-init");
    let remote = seed_repo(&root, "remote", &[(".lnk", "")]);
    let real_home = root.join("mnt/users/alice");
    fs::create_dir_all(&real_home).unwrap();
    fs::write(real_home.join("precious"), "data").unwrap();
    // `lnk_in` uses `home` below the current directory as `$HOME`.
    common::symlink_dir(&real_home, root.join("home"));

    for lnk_home in ["home", ".", "mnt/users/alice", "mnt/users", "mnt"] {
        let output = lnk_in(
            &root.join("."),
            root.join(lnk_home).to_str().unwrap(),
            &["init", "--force", "-r", remote.to_str().unwrap()],
        );

        assert_failure(&output);
        let text = combined_output(&output);
        assert!(
            text.contains("refusing to replace a directory that contains your home directory"),
            "{lnk_home}: {text}"
        );
        assert_eq!(
            fs::read_to_string(real_home.join("precious")).unwrap(),
            "data"
        );
        assert!(common::is_symlink(&root.join("home")), "{lnk_home}");
    }
}

/// Git makes its object files read-only, which blocks their deletion on Windows.
#[test]
fn force_replaces_an_initialized_repository_and_leaves_no_siblings() {
    let root = TestDir::new("lnk-safe-init");
    let remote = seed_repo(&root, "remote", &[(".lnk", ".bashrc\n")]);
    seed_repo(&root, "dot", &[(".lnk", ".vimrc\n"), (".vimrc", "old\n")]);

    let output = lnk_in(
        &root.join("."),
        "dot",
        &["init", "--force", "-r", remote.to_str().unwrap()],
    );

    assert_success(&output);
    assert!(!combined_output(&output).contains("Could not delete"));
    assert_eq!(
        fs::read_to_string(root.join("dot/.lnk")).unwrap(),
        ".bashrc\n"
    );
    assert_eq!(entries(&root.join(".")), ["dot", "remote"]);
}

#[test]
fn an_empty_remote_url_is_an_error_not_a_local_init() {
    let root = TestDir::new("lnk-safe-init");

    for url in ["", "  "] {
        let output = lnk_in(&root.join("."), "dot", &["init", "-r", url]);

        assert_failure(&output);
        let text = combined_output(&output);
        assert!(text.contains("remote URL is empty"), "{text}");
        assert!(!root.join("dot").exists());
    }
}

#[test]
fn does_not_adopt_a_repository_that_git_cannot_read() {
    let root = TestDir::new("lnk-safe-init");
    fs::create_dir_all(root.join("dot/.git")).unwrap();
    fs::write(root.join("dot/.lnk"), ".vimrc\n").unwrap();

    let output = lnk_in(&root.join("."), "dot", &["init"]);

    assert_failure(&output);
    let text = combined_output(&output);
    assert!(!text.contains("adopted"), "{text}");
}
