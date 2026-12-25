//! Moves between filesystems, where a rename is not possible.

use std::{fs, io, path::Path};

use super::{EntryKind, Moved, symlink, unique_sibling, unlink};
use crate::error::{LnkError, Result};

pub(super) fn move_across_devices(src: &Path, dst: &Path) -> Result<Moved> {
    let failed = |err: io::Error| {
        LnkError::filesystem(format!("failed to move file or directory: {err}")).with_path(src)
    };
    if fs::symlink_metadata(dst).is_ok() {
        return Err(failed(io::Error::from(io::ErrorKind::AlreadyExists)));
    }

    // Set the source aside only after the copy is complete, so that a failure
    // at any point leaves `src` untouched.
    let aside = unique_sibling(src, "lnk-moved");
    if let Err(err) = copy_tree(src, dst).and_then(|()| fs::rename(src, &aside)) {
        return Err(match discard(dst) {
            Err(cleanup) if cleanup.kind() != io::ErrorKind::NotFound => failed(err)
                .with_suggestion(format!(
                    "a partial copy remains at {}: {cleanup}",
                    dst.display()
                )),
            _ => failed(err),
        });
    }

    Ok(match discard(&aside) {
        Ok(()) => Moved::Complete,
        Err(_) => Moved::LeftBehind(aside),
    })
}

fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(src)?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        let kind = if src.is_dir() {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        symlink(&fs::read_link(src)?, dst, kind)
    } else if file_type.is_dir() {
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        fs::set_permissions(dst, metadata.permissions())
    } else if file_type.is_file() {
        fs::copy(src, dst).map(|_| ())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("cannot copy special file {}", src.display()),
        ))
    }
}

/// Deletes a file, symlink or directory tree, including read-only entries.
pub(crate) fn discard(path: &Path) -> io::Result<()> {
    let file_type = fs::symlink_metadata(path)?.file_type();
    if file_type.is_symlink() {
        unlink(path)
    } else if file_type.is_dir() {
        make_writable(path)?;
        fs::remove_dir_all(path)
    } else {
        #[cfg(not(unix))]
        clear_read_only(path)?;
        fs::remove_file(path)
    }
}

#[cfg(unix)]
fn make_writable(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::symlink_metadata(dir)?.permissions();
    permissions.set_mode(permissions.mode() | 0o700);
    fs::set_permissions(dir, permissions)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            make_writable(&entry.path())?;
        }
    }
    Ok(())
}

/// Windows refuses to delete read-only files, such as Git's object files.
#[cfg(not(unix))]
fn make_writable(dir: &Path) -> io::Result<()> {
    clear_read_only(dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            make_writable(&entry.path())?;
        } else {
            clear_read_only(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn clear_read_only(path: &Path) -> io::Result<()> {
    let mut permissions = fs::symlink_metadata(path)?.permissions();
    if permissions.readonly() {
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the lint is about Unix modes, and this code never runs there"
        )]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{EntryKind, Moved, move_across_devices, symlink};
    use crate::test_support::TestDir;

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;

        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;

        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn copy_fallback_moves_a_tree_and_its_links() {
        let root = TestDir::new("lnk-transfer");
        let src = root.join("src");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("nested/file"), "data").unwrap();
        symlink(
            Path::new("nested"),
            &src.join("alias"),
            EntryKind::Directory,
        )
        .unwrap();
        let dst = root.join("dst");

        assert_eq!(move_across_devices(&src, &dst).unwrap(), Moved::Complete);

        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        assert_eq!(
            fs::read_link(dst.join("alias")).unwrap(),
            Path::new("nested")
        );
        assert_eq!(fs::read_to_string(dst.join("alias/file")).unwrap(), "data");
    }

    #[cfg(unix)]
    #[test]
    fn copy_fallback_keeps_permissions_and_links_and_removes_the_source() {
        let root = TestDir::new("lnk-transfer");
        let src = root.join("src");
        fs::create_dir_all(src.join("locked")).unwrap();
        fs::write(src.join("locked/secret"), "secret").unwrap();
        set_mode(&src.join("locked/secret"), 0o600);
        fs::write(src.join("run.sh"), "echo").unwrap();
        set_mode(&src.join("run.sh"), 0o755);
        symlink(Path::new("run.sh"), &src.join("alias"), EntryKind::File).unwrap();
        set_mode(&src.join("locked"), 0o555);
        let dst = root.join("dst");

        assert_eq!(move_across_devices(&src, &dst).unwrap(), Moved::Complete);

        assert!(!src.exists());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        assert_eq!(mode(&dst.join("locked")), 0o555);
        assert_eq!(mode(&dst.join("locked/secret")), 0o600);
        assert_eq!(mode(&dst.join("run.sh")), 0o755);
        assert_eq!(
            fs::read_link(dst.join("alias")).unwrap(),
            Path::new("run.sh")
        );
        set_mode(&dst.join("locked"), 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn copy_fallback_keeps_the_source_when_the_copy_fails() {
        let root = TestDir::new("lnk-transfer");
        let src = root.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a"), "a").unwrap();
        fs::write(src.join("unreadable"), "b").unwrap();
        set_mode(&src.join("unreadable"), 0o000);
        let dst = root.join("dst");

        let result = move_across_devices(&src, &dst);
        set_mode(&src.join("unreadable"), 0o644);

        assert!(result.is_err());
        assert!(!dst.exists());
        assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "a");
    }

    #[test]
    fn copy_fallback_never_overwrites_the_destination() {
        let root = TestDir::new("lnk-transfer");
        fs::write(root.join("src"), "new").unwrap();
        fs::write(root.join("dst"), "old").unwrap();

        assert!(move_across_devices(&root.join("src"), &root.join("dst")).is_err());

        assert_eq!(fs::read_to_string(root.join("dst")).unwrap(), "old");
        assert_eq!(fs::read_to_string(root.join("src")).unwrap(), "new");
    }
}
