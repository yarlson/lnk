//! `rm`, `rm --force`, `doctor` and `pull` must never destroy user data.
mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{Sandbox, assert_regular_file, git_stdout, is_symlink};

#[test]
fn force_remove_keeps_a_real_file_that_replaced_the_link() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "old\n");
    sandbox.ok(&["add", ".vimrc"]);
    fs::remove_file(&file).unwrap();
    fs::write(&file, "new and precious\n").unwrap();

    let text = sandbox.ok(&["rm", "--force", ".vimrc"]);

    assert_regular_file(&file, "new and precious\n");
    assert_force_removed(&sandbox, ".vimrc");
    assert!(text.contains("Left in place"), "{text}");
}

fn assert_force_removed(sandbox: &Sandbox, stored: &str) {
    assert!(
        fs::symlink_metadata(sandbox.repo.join(stored)).is_err(),
        "the stored copy is still there"
    );
    assert_eq!(sandbox.index(".lnk"), "");
    assert_eq!(sandbox.status(), "");
}

#[test]
fn force_remove_deletes_its_own_link_and_the_stored_copy() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "data\n");
    sandbox.ok(&["add", ".vimrc"]);

    let text = sandbox.ok(&["rm", "--force", ".vimrc"]);

    assert!(
        fs::symlink_metadata(&file).is_err(),
        "the link is still there"
    );
    assert_force_removed(&sandbox, ".vimrc");
    assert!(!text.contains("Left in place"), "{text}");
}

#[test]
fn force_remove_keeps_links_that_do_not_lead_to_the_stored_copy() {
    // The second target is in the repository, but it is not this entry's file.
    for target in ["../elsewhere", "../lnk/bootstrap.sh"] {
        let sandbox = Sandbox::new("lnk-safe-rm");
        let file = sandbox.write(".vimrc", "data\n");
        sandbox.ok(&["add", ".vimrc"]);
        for path in [
            sandbox.root.join("elsewhere"),
            sandbox.repo.join("bootstrap.sh"),
        ] {
            fs::write(path, "other\n").unwrap();
        }
        common::git(&sandbox.repo, &["add", "-A"]);
        common::git(&sandbox.repo, &["commit", "-m", "lnk: bootstrap"]);
        common::unlink(&file);
        common::symlink_file(target, &file);

        let text = sandbox.ok(&["rm", "--force", ".vimrc"]);

        assert!(is_symlink(&file), "{target}: the link was deleted");
        assert_eq!(fs::read_to_string(&file).unwrap(), "other\n");
        assert_force_removed(&sandbox, ".vimrc");
        assert!(text.contains("Left in place"), "{text}");
    }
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

    let text = sandbox.ok(&["rm", "--force", ".app"]);

    assert_regular_file(&file, "new\n");
    assert_force_removed(&sandbox, ".app");
    assert!(text.contains("Left in place"), "{text}");
}

#[test]
fn force_remove_keeps_a_link_into_another_hosts_storage() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.write(".vimrc", "common\n");
    sandbox.ok(&["add", ".vimrc"]);
    fs::create_dir_all(sandbox.repo.join("work.lnk")).unwrap();
    fs::write(sandbox.repo.join("work.lnk/.vimrc"), "work\n").unwrap();
    common::git(&sandbox.repo, &["add", "-A"]);
    common::git(&sandbox.repo, &["commit", "-m", "lnk: work"]);
    fs::remove_file(&file).unwrap();
    common::symlink_file("../lnk/work.lnk/.vimrc", &file);

    let text = sandbox.ok(&["rm", "--force", ".vimrc"]);

    assert!(is_symlink(&file), "the other host's link was deleted");
    assert_eq!(fs::read_to_string(&file).unwrap(), "work\n");
    assert_force_removed(&sandbox, ".vimrc");
    assert!(text.contains("Left in place"), "{text}");
}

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
    common::push_to_new_remote(&sandbox.root, &sandbox.repo);
    let locked = sandbox.repo.join(".app");
    common::set_mode(&locked, 0o000);

    let outputs = [
        &["doctor"][..],
        &["doctor", "--dry-run"],
        &["--no-emoji", "pull"],
    ]
    .map(|args| sandbox.lnk(args));
    common::set_mode(&locked, 0o755);

    for output in outputs {
        common::assert_failure(&output);
        let text = common::combined_output(&output);
        assert!(text.contains("unable to access managed file"), "{text}");
    }
    assert_eq!(sandbox.index(".lnk"), ".app/config\n");
    assert!(is_symlink(&sandbox.home_path(".app/config")));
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

/// Puts `entries` into an index file and commits it.
fn track(sandbox: &Sandbox, index: &str, entries: &str) {
    fs::write(sandbox.repo.join(index), entries).unwrap();
    common::git(&sandbox.repo, &["add", index]);
    common::git(&sandbox.repo, &["commit", "-m", "lnk: track"]);
}

#[test]
fn remove_never_follows_a_symlink_out_of_storage() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let external = sandbox.root.join("external");
    let precious = common::write_file(&external, "config", "precious\n");
    common::symlink_dir(&external, sandbox.repo.join("out"));
    common::symlink_dir(".git", sandbox.repo.join("meta"));
    // Host storage itself can also be a link.
    common::symlink_dir(".git", sandbox.repo.join("work.lnk"));
    track(&sandbox, ".lnk", "meta/config\nout/config\n");
    track(&sandbox, ".lnk.work", "config\n");
    let git_config = fs::read_to_string(sandbox.repo.join(".git/config")).unwrap();

    for args in [
        &["rm", "--force", "out/config"][..],
        &["rm", "out/config"],
        &["rm", "--force", "meta/config"],
        &["rm", "meta/config"],
        &["rm", "--force", "--host", "work", "config"],
        &["rm", "--host", "work", "config"],
    ] {
        let text = sandbox.fail(args);
        assert!(text.contains("escapes storage root"), "{args:?}: {text}");
        assert_regular_file(&precious, "precious\n");
        assert_regular_file(&sandbox.repo.join(".git/config"), &git_config);
    }
    assert_eq!(sandbox.index(".lnk"), "meta/config\nout/config\n");
}

#[test]
fn remove_refuses_repository_metadata_in_common_storage() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let entries = [
        ".git/config",
        ".lnk",
        ".lnk.work",
        "WorkMac.lnk",
        "WorkMac.lnk/.vimrc",
    ];
    fs::write(sandbox.repo.join(".lnk.work"), "x\n").unwrap();
    // There is no `.lnk.WorkMac`, so the name alone must be enough.
    common::write_file(&sandbox.repo, "WorkMac.lnk/.vimrc", "data\n");
    track(&sandbox, ".lnk", &(entries.join("\n") + "\n"));

    for entry in entries {
        for args in [&["rm", entry][..], &["rm", "--force", entry]] {
            let text = sandbox.fail(args);
            assert!(text.contains("repository metadata"), "{args:?}: {text}");
            assert!(sandbox.repo.join(entry).exists(), "{args:?}");
        }
    }
}

#[test]
fn host_scope_refuses_git_data_and_never_touches_common_metadata() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    track(&sandbox, ".lnk", "x\n");
    common::write_file(&sandbox.repo, "work.lnk/.git/config", "data\n");
    fs::write(sandbox.repo.join(".lnk.work"), ".git/config\n").unwrap();

    for args in [
        &["rm", "--host", "work", ".git/config"][..],
        &["rm", "--force", "--host", "work", ".git/config"],
    ] {
        let text = sandbox.fail(args);
        assert!(text.contains("repository metadata"), "{args:?}: {text}");
    }
    assert!(sandbox.repo.join("work.lnk/.git/config").exists());
    fs::remove_dir_all(sandbox.repo.join("work.lnk")).unwrap();
    fs::remove_file(sandbox.repo.join(".lnk.work")).unwrap();

    // Below host storage these names are ordinary files, which `add` accepts too.
    for name in [".lnk", ".lnk.work", "WorkMac.lnk"] {
        for force in [false, true] {
            let file = sandbox.write(name, "mine\n");
            sandbox.ok(&["add", "--host", "work", name]);
            if force {
                sandbox.ok(&["rm", "--force", "--host", "work", name]);
            } else {
                sandbox.ok(&["rm", "--host", "work", name]);
                assert_regular_file(&file, "mine\n");
            }
            assert_eq!(sandbox.index(".lnk"), "x\n", "{name}");
            assert_eq!(sandbox.index(".lnk.work"), "", "{name}");
        }
    }
}

#[test]
fn remove_leaves_no_empty_directories_in_storage() {
    for remove in [&["rm"][..], &["rm", "--force"]] {
        let sandbox = Sandbox::new("lnk-safe-rm");
        sandbox.write(".config/app/file", "data\n");
        sandbox.write(".config/other", "data\n");
        sandbox.ok(&["add", ".config/app/file", ".config/other"]);

        sandbox.ok(&[remove, &[".config/app/file"]].concat());

        assert!(!sandbox.repo.join(".config/app").exists(), "{remove:?}");
        assert!(sandbox.repo.join(".config/other").exists(), "{remove:?}");
        sandbox.write(".config/app/file", "data\n");
        sandbox.ok(&["add", ".config/app"]);
        assert!(is_symlink(&sandbox.home_path(".config/app")), "{remove:?}");
    }
}

#[test]
fn parent_components_after_a_symlink_mean_the_parent_of_its_target() {
    for from_inside in [true, false] {
        let sandbox = Sandbox::new("lnk-safe-rm");
        fs::create_dir_all(sandbox.home_path("a/b")).unwrap();
        let link = sandbox.home_path("link");
        common::symlink_dir(sandbox.home_path("a/b"), &link);
        let intended = sandbox.write("a/target", "intended\n");
        let sibling = sandbox.write("target", "sibling\n");
        sandbox.ok(&["add", "a/target", "target"]);

        let (dir, path) = if from_inside {
            (&link, "../target")
        } else {
            (&sandbox.home, "link/../target")
        };
        let output = sandbox
            .command(&["rm", "--force", path])
            .current_dir(dir)
            .env("PWD", dir)
            .output()
            .unwrap();

        common::assert_success(&output);
        assert_eq!(sandbox.index(".lnk"), "target\n");
        assert!(fs::symlink_metadata(&intended).is_err());
        assert_eq!(fs::read_to_string(&sibling).unwrap(), "sibling\n");
    }
}

/// Tracks `name` as the Go version did: the index entry, the stored copy and a link at `link`.
fn track_legacy(sandbox: &Sandbox, name: &str, link: &Path) -> PathBuf {
    let stored = common::write_file(&sandbox.repo, name, "data\n");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    common::symlink_file(&stored, link);
    common::git(&sandbox.repo, &["add", "-A"]);
    track(sandbox, ".lnk", &format!("{name}\n"));
    stored
}

/// The Go name of a path outside the home directory.
#[cfg(unix)]
fn root_stripped(path: &Path) -> &str {
    path.strip_prefix("/").unwrap().to_str().unwrap()
}

#[cfg(unix)]
#[test]
fn remove_restores_a_legacy_entry_outside_home() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.root.join("outside/app.conf");
    let stored = track_legacy(&sandbox, root_stripped(&file), &file);

    let text = sandbox.ok(&["rm", file.to_str().unwrap()]);

    assert_regular_file(&file, "data\n");
    assert_force_removed(&sandbox, root_stripped(&file));
    assert!(fs::symlink_metadata(&stored).is_err());
    assert!(text.contains("app.conf"), "{text}");
}

#[cfg(unix)]
#[test]
fn force_remove_drops_a_legacy_entry_outside_home() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.root.join("outside/app.conf");
    track_legacy(&sandbox, root_stripped(&file), &file);

    sandbox.ok(&["rm", "--force", file.to_str().unwrap()]);

    assert!(
        fs::symlink_metadata(&file).is_err(),
        "the link is still there"
    );
    assert_force_removed(&sandbox, root_stripped(&file));
}

#[test]
fn remove_reaches_a_legacy_entry_through_a_parent_that_leaves_home() {
    for force in [false, true] {
        let sandbox = Sandbox::new("lnk-safe-rm");
        let outside = sandbox.root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        common::symlink_dir(&outside, sandbox.home_path("out"));
        track_legacy(&sandbox, "out/file", &sandbox.home_path("out/file"));

        if force {
            sandbox.ok(&["rm", "--force", "out/file"]);
            assert!(fs::symlink_metadata(outside.join("file")).is_err());
        } else {
            sandbox.ok(&["rm", "out/file"]);
            assert_regular_file(&outside.join("file"), "data\n");
        }
        assert_force_removed(&sandbox, "out/file");
    }
}

#[cfg(unix)]
#[test]
fn remove_outside_home_never_takes_an_entry_that_home_uses() {
    let sandbox = Sandbox::new("lnk-safe-rm");
    let file = sandbox.root.join("outside/app.conf");
    let name = root_stripped(&file);
    let home_link = sandbox.home_path(name);
    let stored = track_legacy(&sandbox, name, &home_link);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    common::symlink_file(&stored, &file);

    for args in [
        &["rm", "--force", file.to_str().unwrap()][..],
        &["rm", file.to_str().unwrap()],
    ] {
        let text = sandbox.fail(args);

        assert!(text.contains("home directory"), "{args:?}: {text}");
        assert!(is_symlink(&file), "{args:?}");
        assert!(is_symlink(&home_link), "{args:?}");
        assert_regular_file(&stored, "data\n");
        assert_eq!(sandbox.index(".lnk"), format!("{name}\n"));
        assert_eq!(sandbox.status(), "");
    }
}
