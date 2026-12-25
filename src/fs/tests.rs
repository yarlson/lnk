use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{
    EntryKind, FileSystem, SymlinkStatus, discard, is_safe_link_path, prune_empty_parents,
    relative_path, storage_path_for_relative, symlink,
};
use crate::{error::ErrorKind, test_support::TestDir};

#[test]
fn relative_symlink_creation_and_validation_use_real_symlinks() {
    let root = TestDir::new("lnk-fs");
    let storage = root.join("repo/.bashrc");
    let link = root.join("home/.bashrc");
    fs::create_dir_all(storage.parent().unwrap()).unwrap();
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    fs::write(&storage, "export PATH").unwrap();

    FileSystem::create_relative_symlink(&storage, &link).unwrap();

    let raw_target = fs::read_link(&link).unwrap();
    assert!(!raw_target.is_absolute());
    assert_eq!(
        FileSystem::symlink_status(&link, &storage).unwrap(),
        SymlinkStatus::Valid
    );
}

#[test]
fn validation_accepts_files_and_directories_and_rejects_missing_paths() {
    let root = TestDir::new("lnk-fs");
    let file = root.join(".bashrc");
    let dir = root.join(".config");
    fs::write(&file, "export PATH").unwrap();
    fs::create_dir(&dir).unwrap();

    FileSystem::validate_file_for_add(&file).unwrap();
    FileSystem::validate_file_for_add(&dir).unwrap();

    let err = FileSystem::validate_file_for_add(root.join(".missing")).unwrap_err();
    assert_eq!(err.kind(), &ErrorKind::FileSystem);
    assert_eq!(err.message(), "file or directory not found");
}

#[test]
fn relative_path_calculation_is_home_portable_shape() {
    let root = TestDir::new("lnk-fs");
    let link_dir = root.join("home/.config");
    let target = root.join("repo/.config/app.toml");
    fs::create_dir_all(&link_dir).unwrap();
    fs::create_dir_all(target.parent().unwrap()).unwrap();

    assert_eq!(
        relative_path(&link_dir, &target).unwrap(),
        PathBuf::from("../../repo/.config/app.toml")
    );
}

#[test]
fn symlink_status_detects_missing_stale_and_real_file() {
    let root = TestDir::new("lnk-fs");
    let expected = root.join("repo/.vimrc");
    let other = root.join("repo/.other");
    let link = root.join("home/.vimrc");
    fs::create_dir_all(expected.parent().unwrap()).unwrap();
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    fs::write(&expected, "set number").unwrap();
    fs::write(&other, "set relativenumber").unwrap();

    assert_eq!(
        FileSystem::symlink_status(&link, &expected).unwrap(),
        SymlinkStatus::Missing
    );

    FileSystem::create_relative_symlink(&other, &link).unwrap();
    assert!(matches!(
        FileSystem::symlink_status(&link, &expected).unwrap(),
        SymlinkStatus::Stale { .. }
    ));

    fs::remove_file(&link).unwrap();
    fs::write(&link, "real").unwrap();
    assert_eq!(
        FileSystem::symlink_status(&link, &expected).unwrap(),
        SymlinkStatus::NotSymlink
    );
}

#[test]
fn storage_path_rejects_escape_entries() {
    let root = TestDir::new("lnk-fs");

    assert_eq!(
        storage_path_for_relative(root.path(), ".config/app").unwrap(),
        root.join(".config/app")
    );

    let err = storage_path_for_relative(root.path(), "../outside").unwrap_err();
    assert_eq!(err.kind(), &ErrorKind::FileSystem);

    let err = storage_path_for_relative(root.path(), "/absolute").unwrap_err();
    assert_eq!(err.kind(), &ErrorKind::FileSystem);

    for empty in ["", ".", "./."] {
        let err = storage_path_for_relative(root.path(), empty).unwrap_err();
        assert_eq!(err.kind(), &ErrorKind::FileSystem, "{empty:?}");
    }
}

#[test]
fn backup_rename_uses_lnk_backup_suffix() {
    let root = TestDir::new("lnk-fs");
    let path = root.join(".bashrc");
    fs::write(&path, "old").unwrap();

    let backup = FileSystem::backup_rename(&path).unwrap();

    assert_eq!(backup, root.join(".bashrc.lnk-backup"));
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(backup).unwrap(), "old");
}

#[test]
fn backup_rename_refuses_to_overwrite_existing_backup() {
    let root = TestDir::new("lnk-fs");
    let path = root.join(".bashrc");
    let backup = root.join(".bashrc.lnk-backup");
    fs::write(&path, "new").unwrap();
    fs::write(&backup, "old backup").unwrap();

    let err = FileSystem::backup_rename(&path).unwrap_err();

    assert_eq!(err.message(), "backup path already exists");
    assert_eq!(err.path(), Some(&backup));
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "old backup");
}

#[test]
fn move_path_creates_destination_parent_and_moves_directory() {
    let root = TestDir::new("lnk-fs");
    let src = root.join("src");
    let dst = root.join("nested/dst");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("config"), "value").unwrap();

    assert_eq!(
        FileSystem::move_path(&src, &dst).unwrap(),
        super::Moved::Complete
    );

    assert!(!src.exists());
    assert_eq!(fs::read_to_string(dst.join("config")).unwrap(), "value");
}

#[test]
fn relative_symlink_resolves_inside_a_symlinked_parent() {
    let root = TestDir::new("lnk-fs");
    let storage = root.join("repo/vimrc");
    fs::create_dir_all(storage.parent().unwrap()).unwrap();
    fs::create_dir_all(root.join("home")).unwrap();
    fs::create_dir_all(root.join("cloud/deep/vim")).unwrap();
    fs::write(&storage, "set number").unwrap();
    link_dir(&root.join("cloud/deep/vim"), &root.join("home/.vim"));
    let link = root.join("home/.vim/vimrc");

    FileSystem::create_relative_symlink(&storage, &link).unwrap();

    assert_eq!(fs::read_to_string(&link).unwrap(), "set number");
    assert_eq!(
        FileSystem::symlink_status(&link, &storage).unwrap(),
        SymlinkStatus::Valid
    );
}

fn link_dir(target: &Path, link: &Path) {
    symlink(target, link, EntryKind::Directory).unwrap();
}

#[test]
fn remove_symlink_refuses_anything_but_a_symlink() {
    let root = TestDir::new("lnk-fs");
    let file = root.join("file");
    let dir = root.join("dir");
    fs::write(&file, "data").unwrap();
    fs::create_dir(&dir).unwrap();

    for path in [&file, &dir] {
        let err = FileSystem::remove_symlink(path).unwrap_err();
        assert_eq!(err.message(), "path is not a symlink");
        assert!(path.exists());
    }
}

#[test]
fn prune_stops_at_the_first_directory_with_content_and_at_the_root() {
    let root = TestDir::new("lnk-fs");
    let storage = root.join("storage");
    fs::create_dir_all(storage.join("a/b/c")).unwrap();
    fs::create_dir_all(storage.join("x/y")).unwrap();
    fs::write(storage.join("a/keep"), "data").unwrap();

    prune_empty_parents(&storage.join("a/b/c/gone"), &storage);
    prune_empty_parents(&storage.join("x/y/gone"), &storage);
    assert!(storage.join("a/keep").exists());
    assert!(!storage.join("a/b").exists());
    assert!(!storage.join("x").exists());

    fs::remove_file(storage.join("a/keep")).unwrap();
    prune_empty_parents(&storage.join("a/gone"), &storage);
    assert!(storage.exists(), "the storage root was deleted");
}

#[test]
fn link_paths_must_not_be_reached_through_a_link_in_the_repository() {
    let root = TestDir::new("lnk-fs");
    let home = root.join("home");
    let repo = home.join("lnk");
    for dir in ["lnk", ".ssh", "cloud/vim", "chain"] {
        fs::create_dir_all(home.join(dir)).unwrap();
    }
    fs::create_dir(root.join("external")).unwrap();
    // `trick` and `hop/vim` both end inside home, but only by way of the repository.
    link_dir(&home.join(".ssh"), &repo.join("stored"));
    link_dir(&repo.join("stored"), &home.join("trick"));
    link_dir(&home.join("trick"), &home.join("chain/next"));
    link_dir(&home.join("cloud/vim"), &home.join(".vim"));
    link_dir(&root.join("external"), &home.join("outside"));
    link_dir(&home.join("loop-b"), &home.join("loop-a"));
    link_dir(&home.join("loop-a"), &home.join("loop-b"));

    for safe in [".vimrc", ".vim/vimrc", "new/dir/file", ".ssh/config"] {
        assert!(is_safe_link_path(&home.join(safe), &home, &repo), "{safe}");
    }
    for unsafe_path in [
        "trick/config",
        "chain/next/config",
        "outside/file",
        "loop-a/file",
        "lnk/file",
        "lnk",
    ] {
        assert!(
            !is_safe_link_path(&home.join(unsafe_path), &home, &repo),
            "{unsafe_path}"
        );
    }
}

/// Only Windows refuses to delete read-only files, so only there can this fail.
#[test]
fn discard_deletes_read_only_files_and_trees_but_not_link_targets() {
    let root = TestDir::new("lnk-fs");
    let read_only = |path: &Path| {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions).unwrap();
    };
    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("target/kept"), "data").unwrap();
    fs::create_dir_all(root.join("tree/objects")).unwrap();
    for file in ["tree/objects/a", "tree/b", "single"] {
        fs::write(root.join(file), "data").unwrap();
        read_only(&root.join(file));
    }
    link_dir(&root.join("target"), &root.join("tree/link"));

    discard(&root.join("tree")).unwrap();
    discard(&root.join("single")).unwrap();

    assert!(!root.join("tree").exists());
    assert!(!root.join("single").exists());
    assert_eq!(
        fs::read_to_string(root.join("target/kept")).unwrap(),
        "data"
    );
}
