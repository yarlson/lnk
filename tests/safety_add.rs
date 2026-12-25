//! `add` must reject anything it cannot manage safely, before it changes a file.
mod common;

use std::fs;

use common::{Sandbox, assert_regular_file, git, is_symlink};

/// Hard-link identity uses `(dev, ino)`, which stable `std` exposes on Unix only.
#[cfg(unix)]
#[test]
fn rejects_the_same_file_listed_under_two_names() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let file = sandbox.write("notes", "data\n");
    fs::hard_link(&file, sandbox.home_path("alias")).unwrap();

    sandbox.fail(&["add", "notes", "alias"]);

    assert_regular_file(&file, "data\n");
    assert!(!sandbox.repo.join("notes").exists());
    assert_eq!(sandbox.index(".lnk"), "");
}

#[test]
fn rejects_case_variant_duplicates_on_case_insensitive_filesystems() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let file = sandbox.write("README.md", "data\n");
    if !sandbox.home_path("readme.md").exists() {
        return;
    }

    sandbox.fail(&["add", "README.md", "readme.md"]);

    assert_regular_file(&file, "data\n");
    assert!(!sandbox.repo.join("README.md").exists());
}

#[test]
fn rejects_ancestor_and_descendant_in_one_batch() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let file = sandbox.write(".config/app/file", "data\n");

    for args in [
        ["add", ".config/app", ".config/app/file"],
        ["add", ".config/app/file", ".config/app"],
    ] {
        sandbox.fail(&args);
        assert_regular_file(&file, "data\n");
        assert!(!is_symlink(&sandbox.home_path(".config/app")));
        assert!(!sandbox.repo.join(".config/app").exists());
    }
}

#[test]
fn rejects_a_child_of_a_managed_directory_in_every_scope() {
    let sandbox = Sandbox::new("lnk-safe-add");
    sandbox.write(".config/app/file", "data\n");
    sandbox.ok(&["add", ".config/app"]);
    let child = sandbox.write(".config/app/new", "new\n");

    for args in [
        vec!["add", ".config/app/new"],
        vec!["add", "--host", "work", ".config/app/new"],
    ] {
        let text = sandbox.fail(&args);
        assert!(text.contains("already managed"), "{text}");
        assert!(!text.contains("remove the existing repo copy"), "{text}");
        assert_regular_file(&child, "new\n");
    }
}

#[test]
fn rejects_a_directory_that_holds_an_entry_managed_by_another_scope() {
    let sandbox = Sandbox::new("lnk-safe-add");
    sandbox.write(".config/app/file", "data\n");
    sandbox.ok(&["add", ".config/app/file"]);

    let text = sandbox.fail(&["add", "--host", "work", ".config/app"]);

    assert!(text.contains("already managed"), "{text}");
    assert!(!is_symlink(&sandbox.home_path(".config/app")));
}

#[test]
fn rejects_files_outside_home_for_add_and_rm() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let outside = sandbox.root.join("outside.conf");
    fs::write(&outside, "data\n").unwrap();
    let outside_text = outside.to_str().unwrap();

    for command in ["add", "rm"] {
        let text = sandbox.fail(&[command, outside_text]);
        assert!(text.contains("home directory"), "{text}");
    }

    assert_regular_file(&outside, "data\n");
    assert_eq!(sandbox.index(".lnk"), "");
}

#[test]
fn rejects_home_itself() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let file = sandbox.write(".bashrc", "data\n");

    for args in [vec!["add", "."], vec!["add", "--recursive", "."]] {
        let text = sandbox.fail(&args);
        assert!(text.contains("home directory itself"), "{text}");
        assert_regular_file(&file, "data\n");
    }
}

#[test]
fn rejects_the_repository_its_contents_and_its_ancestors() {
    let root = common::TestDir::new("lnk-safe-add");
    let home = root.join("home");
    let repo = home.join(".config/lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    common::configure_git(&repo);
    fs::write(repo.join("inside"), "data\n").unwrap();

    for args in [
        vec!["add", ".config/lnk"],
        vec!["add", ".config/lnk/inside"],
        vec!["add", ".config"],
        vec!["add", "--recursive", ".config"],
    ] {
        let output = common::lnk_command(&repo, &args)
            .current_dir(&home)
            .env("HOME", &home)
            .env("PWD", &home)
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        common::assert_failure(&output);
        let text = common::combined_output(&output);
        assert!(text.contains("lnk repository"), "{args:?}: {text}");
        assert!(repo.join(".git").is_dir(), "{args:?} moved the repository");
        assert_regular_file(&repo.join("inside"), "data\n");
    }
}

#[test]
fn rejects_names_reserved_by_the_repository_layout() {
    let sandbox = Sandbox::new("lnk-safe-add");

    for name in [
        ".lnk",
        ".lnk.work",
        "bootstrap.sh",
        "work.lnk/file",
        ".git/config",
    ] {
        let file = sandbox.write(name, "data\n");
        let text = sandbox.fail(&["add", name]);
        assert!(text.contains("reserved"), "{name}: {text}");
        assert_regular_file(&file, "data\n");
    }

    let text = sandbox.fail(&["add", "--host", "work", ".git/config"]);
    assert!(text.contains("reserved"), "{text}");
}

#[test]
fn rejects_a_directory_with_a_nested_git_repository_unless_recursive() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let file = sandbox.write(".vim/plugin/init.vim", "data\n");
    git(&sandbox.home_path(".vim/plugin"), &["init", "-b", "main"]);

    let text = sandbox.fail(&["add", ".vim"]);
    assert!(text.contains("nested Git repository"), "{text}");
    assert_regular_file(&file, "data\n");

    sandbox.ok(&["add", "--recursive", ".vim"]);
    assert_eq!(sandbox.index(".lnk"), ".vim/plugin/init.vim\n");
    assert!(sandbox.home_path(".vim/plugin/.git").is_dir());
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_and_never_follows_a_symlinked_root() {
    let sandbox = Sandbox::new("lnk-safe-add");
    let external = sandbox.root.join("external");
    fs::create_dir_all(&external).unwrap();
    fs::write(external.join("secret"), "data\n").unwrap();
    common::symlink(&external, sandbox.home_path("linked-dir"));
    let target = sandbox.write("real", "data\n");
    common::symlink("real", sandbox.home_path("linked-file"));

    for args in [
        vec!["add", "linked-file"],
        vec!["add", "linked-dir"],
        vec!["add", "--recursive", "linked-dir"],
    ] {
        let text = sandbox.fail(&args);
        assert!(text.contains("symbolic link"), "{args:?}: {text}");
    }

    assert_regular_file(&external.join("secret"), "data\n");
    assert_regular_file(&target, "data\n");
    assert_eq!(sandbox.index(".lnk"), "");
}

#[cfg(unix)]
#[test]
fn recursive_add_skips_symlinks() {
    let sandbox = Sandbox::new("lnk-safe-add");
    sandbox.write("dir/real", "data\n");
    common::symlink("real", sandbox.home_path("dir/relative"));
    common::symlink("missing", sandbox.home_path("dir/broken"));

    sandbox.ok(&["add", "--recursive", "dir"]);

    assert_eq!(sandbox.index(".lnk"), "dir/real\n");
    assert!(is_symlink(&sandbox.home_path("dir/relative")));
    assert!(is_symlink(&sandbox.home_path("dir/broken")));
}

#[test]
fn reports_a_missing_file_plainly() {
    let sandbox = Sandbox::new("lnk-safe-add");

    let text = sandbox.fail(&["add", "missing"]);

    assert!(text.contains("file or directory not found"), "{text}");
}

#[cfg(unix)]
#[test]
fn failed_add_leaves_nothing_staged() {
    for seed_commit in [false, true] {
        let sandbox = Sandbox::new("lnk-safe-add");
        if seed_commit {
            sandbox.write("seed", "seed\n");
            sandbox.ok(&["add", "seed"]);
        }
        let file = sandbox.write(".vimrc", "data\n");
        common::install_failing_pre_commit_hook(&sandbox.repo);

        sandbox.fail(&["add", ".vimrc"]);

        assert_regular_file(&file, "data\n");
        let staged = common::git_stdout(&sandbox.repo, &["diff", "--cached", "--name-only"]);
        assert_eq!(staged, "", "seed_commit={seed_commit}");
        assert_eq!(sandbox.status(), "", "seed_commit={seed_commit}");
    }
}
