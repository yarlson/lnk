# Add / Remove Flow

The `add` family is the most defensively-coded path in the codebase because it mutates user files, the index, and Git in three steps that can each fail.

## Single-file add (`lnk add <file>`)

`src/cli/mutate.rs` routes `add` to `MutationService::add`. Steps:

1. `FileSystem::validate_file_for_add` — must exist, must be a regular file or directory.
2. Compute the absolute source path and relative path (home-relative; `/`-stripped for paths outside `$HOME`).
3. Create the destination parent directory where destination = `Tracker::host_storage_path()/relative_path`.
4. Check the index — if `relative_path` is already in `.lnk`/`.lnk.<host>`, return `ErrorKind::AlreadyManaged`.
5. Read source metadata before the move.
6. `FileSystem::move_path(source, destination)` — rename file or directory.
7. `FileSystem::create_relative_symlink(destination, source)` — relative symlink. On failure, move the file back and return.
8. `Tracker::add_managed_item(relative_path)` — read, append, sort, write.
9. `Git::add(<git_path>)` where `git_path = relative_path` for common or `<host>.lnk/<relative_path>` for host scope.
10. `Git::add(<index file>)`.
11. `Git::commit("lnk: added <basename>")`.

Each Git/track step rolls back the prior steps (delete symlink, remove index entry, move file back) before returning.

## Multi-file add (`lnk add <fileA> <fileB> ...`)

The mutation service runs three explicit phases:

- **validate** — for every path: validate, compute absolute and relative paths, reject duplicates against the index, capture metadata. Pure read-only; any failure aborts before touching the filesystem.
- **process** — for each validated file: ensure the destination directory, move into place, create the relative symlink, append to the index, push a rollback action onto a stack. Any failure unwinds the stack in reverse order: delete symlink, remove index entry, move back.
- **commit** — `git add` every storage path, `git add` the index file, then a single `Git::commit("lnk: added N files")`. On any failure, roll back processed files and return an error.

The result is exactly one commit per CLI invocation, even with hundreds of files.

Success output lists up to 5 source files, rendered home-relative (~/dir/file) via `display_source_path` to disambiguate files with identical basenames in different directories. If more than 5 files were added, additional files are collapsed into "... and N more files".

## Recursive add (`lnk add --recursive <dir>...`)

Recursive add walks each path, collecting regular files and symlinks into a flat list, then forwards to the same validation/process/commit pipeline. If the total exceeds 10 files (`PROGRESS_THRESHOLD`) and the caller passes a progress callback, progress is reported per file; otherwise progress is skipped to keep tests deterministic.

Progress updates with carriage-return redraws (format: `⏳ Processing N/Total: file`) are only emitted when stdout is a terminal. In non-TTY contexts (piped output), progress text is omitted entirely.

Success output lists the first 5 files with source paths rendered home-relative (~/dir/file). If more than 5 files were added, remaining files are collapsed into "... and N more files" to keep the listing compact.

## Dry run (`lnk add --dry-run`)

`MutationService::preview_add` runs the validation pass only — walking directories iff `recursive` — and returns the list of files that would be added. It uses the same duplicate-check against the index but performs no moves, no symlinks, no Git operations.

Output displays all files using `display_source_path`, which renders paths as home-relative (~/dir/file) to disambiguate files with identical basenames in different directories. The dry-run preview is not truncated; all matched files are shown for full verification before committing changes.

## Remove (`lnk rm <file>`)

`MutationService::remove`:

1. Compute the absolute source path, then `FileSystem::symlink_status(source, expected_target)` — must be a symlink whose resolved target matches the expected repo path. Otherwise returns `ErrorKind::NotManaged` with a suggestion.
2. Compute `relative_path`, confirm it appears in the index (else `ErrorKind::NotManaged`).
3. Read the symlink target.
4. Remove the symlink.
5. `Tracker::remove_managed_item`.
6. `Git::remove(<gitPath>)` — uses `--cached` (and `-r` for directories) so storage stays on disk for the next step.
7. `Git::add(<index file>)`, `Git::commit("lnk: removed <basename>")`.
8. `FileSystem::move_path(target, source)` — restore the original file or directory in place of the symlink.

Output displays the removal summary with path formatting and confirms the original file was restored. When `--host` is set, the host name is included in the success message.

## Force remove (`lnk rm --force <file>`)

`MutationService::remove_force` is for cases where the symlink is already gone or pointing nowhere useful. It skips the symlink validation, best-effort-removes the symlink, removes the index entry, best-effort `git rm --cached`, commits `lnk: force removed <basename>`, then deletes the storage copy under the repo path. There is no original file to restore in this path. Output explicitly states "Tracking cleanup only — no file was restored to your home directory" so the user understands the asymmetry. When `--host` is set, the host name is included in the message.
