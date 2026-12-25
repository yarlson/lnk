# Add / Remove Flow

The `add` family is the most defensively-coded path in the codebase because it mutates user files, the index, and Git in three steps that can each fail.

## Validation (`lnk add <file> ...`)

`src/cli/mutate.rs` routes `add` to `MutationService::add`. All checks run before the first change (`src/mutate/validate.rs`):

- The path exists and is a regular file or directory. Symlinks are refused.
- It is inside the home directory, and is not the home directory. A symlinked parent must not lead out of the home directory. `..` after a symlink means the parent of the link's target, as for the operating system.
- It is not the lnk repository, inside it, or a parent of it.
- Its name is not reserved (see [repo-layout](../repo-layout.md#reserved-names)) and has no line break.
- It is not already managed, and no parent is managed in any scope.
- A directory holds no managed item (also when the item is named through a symlink or in another case) and no `.git` entry, and is not empty.
- One command does not name the same file twice (compared by file identity) or a directory and a file inside it, also through a symlinked parent.
- The storage path is free.

## Process and commit

For each file: `FileSystem::move_path` into storage, create the relative symlink, add the index entry. Then stage every storage path and the index, and make one commit: `lnk: added <basename>`, `lnk: added N files`, or `lnk: added N files recursively`.

A failure undoes the completed files in reverse order and restores the index file. Directories that become empty in storage are deleted. An undo step that depends on a failed step is skipped, and the error lists what could not be undone. A failed commit also unstages the changes.

Success output lists up to 5 source files, rendered home-relative (~/dir/file) via `display_source_path`, then "... and N more files".

## Recursive add (`lnk add --recursive <dir>...`)

Walks each directory and collects regular files. Symlinks and `.git` entries are skipped. The files then go through the same pipeline.

With more than 10 files, progress (`⏳ Processing N/Total: file`) is shown only when stdout is a terminal, and the line is cleared at the end.

## Dry run (`lnk add --dry-run`)

`MutationService::preview_add` runs the validation pass only — walking directories iff `recursive` — and returns the list of files that would be added. It uses the same duplicate-check against the index but performs no moves, no symlinks, no Git operations.

Output displays all files using `display_source_path`, which renders paths as home-relative (~/dir/file) to disambiguate files with identical basenames in different directories. The dry-run preview is not truncated; all matched files are shown for full verification before committing changes.

## Remove (`lnk rm <file>`)

`MutationService::remove`:

1. Compute the home-relative path and confirm it is in the index (else `ErrorKind::NotManaged`). For paths that leave home, see [entries from the Go version](#entries-from-the-go-version).
2. Confirm the path is a symlink to the expected stored file.
3. Confirm the stored file exists. Nothing has changed up to here.
4. Remove the symlink.
5. Move the stored file back.
6. Remove the index entry.
7. `git rm --cached`, stage the index, commit `lnk: removed <basename>`.

A failure in steps 5-7 puts back the stored file, symlink, index entry and git index. After success, parent directories that are now empty in storage are deleted.

Both forms of `rm` refuse an entry that belongs to git, an index or host storage, and an entry that a symlink inside the repository would lead elsewhere.

Output displays the removal summary and confirms the original file was restored. When `--host` is set, the host name is included in the success message.

## Force remove (`lnk rm --force <file>`)

`MutationService::remove_force` is for cases where the symlink is already gone. It removes the home path only if it is a symlink to the expected file; anything else is kept and reported. It then drops the index entry, commits `lnk: force removed <basename>`, and deletes the stored copy. If the commit fails, the symlink, index entry and git index are restored.

Output explicitly states "Tracking cleanup only — no file was restored to your home directory". When `--host` is set, the host name is included in the message.

## Entries from the Go version

The Go version also added paths outside the home directory, and indexed them by the absolute path without the leading `/`. It indexed a path below a symlinked parent that leaves home by its home-relative name. When the home-directory check rejects a `rm` or `rm --force` argument, lnk looks that name up in the active index. If it is not tracked, the check's error stands. It also stands for an outside path when `~/<name>` is lnk's link to the stored copy, because the entry is then in use there. Windows has no outside-home names.
