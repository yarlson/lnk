//! Symlinked homes and parents, and file names that need care.
mod common;

use std::fs;

use common::{Sandbox, assert_regular_file, git_stdout};

#[cfg(unix)]
#[test]
fn accepts_a_home_directory_reached_through_a_symlink() {
    let sandbox = Sandbox::new("lnk-paths");
    let linked_home = sandbox.root.join("linked-home");
    common::symlink(&sandbox.home, &linked_home);
    sandbox.write(".vimrc", "data\n");
    sandbox.write(".bashrc", "data\n");

    // The shell names the directory through the link, so `$PWD` matches `$HOME`.
    // The second run has `$HOME` through the link and the directory physical.
    for (file, pwd) in [(".vimrc", &linked_home), (".bashrc", &sandbox.home)] {
        let output = sandbox
            .command(&["add", file])
            .env("HOME", &linked_home)
            .env("PWD", pwd)
            .current_dir(pwd)
            .output()
            .unwrap();
        common::assert_success(&output);
        assert!(common::is_symlink(&sandbox.home_path(file)));
    }
    assert_eq!(sandbox.index(".lnk"), ".bashrc\n.vimrc\n");
}

#[cfg(unix)]
#[test]
fn links_inside_a_symlinked_parent_resolve_and_pass_doctor() {
    let sandbox = Sandbox::new("lnk-paths");
    fs::create_dir_all(sandbox.home_path("cloud/sync/vim")).unwrap();
    common::symlink(
        sandbox.home_path("cloud/sync/vim"),
        sandbox.home_path(".vim"),
    );
    let file = sandbox.write(".vim/vimrc", "set number\n");

    sandbox.ok(&["add", ".vim/vimrc"]);

    assert!(common::is_symlink(&file));
    assert_eq!(fs::read_to_string(&file).unwrap(), "set number\n");
    let doctor = sandbox.ok(&["doctor", "--dry-run"]);
    assert!(doctor.contains("No issues found"), "{doctor}");
    sandbox.ok(&["rm", ".vim/vimrc"]);
    assert_regular_file(&file, "set number\n");
}

#[test]
fn file_names_are_literal_paths_not_patterns() {
    let sandbox = Sandbox::new("lnk-paths");
    sandbox.write("x1", "one\n");
    sandbox.write("x[1]", "bracket\n");
    sandbox.ok(&["add", "x1"]);
    sandbox.ok(&["add", "x[1]"]);

    sandbox.ok(&["rm", "x[1]"]);

    assert_eq!(git_stdout(&sandbox.repo, &["ls-files"]), ".lnk\nx1\n");
}

#[test]
fn keeps_spaces_around_file_names() {
    let sandbox = Sandbox::new("lnk-paths");
    let file = sandbox.write(" spaced", "data\n");

    sandbox.ok(&["add", " spaced"]);

    assert_eq!(sandbox.index(".lnk"), " spaced\n");
    sandbox.ok(&["rm", " spaced"]);
    assert_regular_file(&file, "data\n");
}

#[cfg(unix)]
#[test]
fn rejects_file_names_with_line_breaks() {
    let sandbox = Sandbox::new("lnk-paths");
    let file = sandbox.write("two\nlines", "data\n");

    sandbox.fail(&["add", "two\nlines"]);

    assert_regular_file(&file, "data\n");
    assert_eq!(sandbox.index(".lnk"), "");
}

#[test]
fn list_all_reports_a_broken_host_index_and_continues() {
    let sandbox = Sandbox::new("lnk-paths");
    fs::write(sandbox.repo.join(".lnk"), ".bashrc\n").unwrap();
    fs::write(sandbox.repo.join(".lnk.bad"), b"\xff\n").unwrap();
    fs::write(sandbox.repo.join(".lnk.good"), ".zshrc\n").unwrap();
    fs::write(sandbox.repo.join(".lnk.good.swp"), "swap").unwrap();
    fs::create_dir(sandbox.repo.join(".lnk.directory")).unwrap();

    let text = sandbox.ok(&["--no-emoji", "list", "--all"]);

    assert!(text.contains("Host: bad (error:"), "{text}");
    assert!(text.contains("not valid UTF-8"), "{text}");
    assert!(text.contains("Host: good (1 item)"), "{text}");
    assert!(
        !text.contains("swp") && !text.contains("directory"),
        "{text}"
    );
}
