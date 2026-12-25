# Sync Flow — status / diff / push / pull / list

All sync operations require the repo path to be a Git repository; otherwise they return `ErrorKind::NotInitialized` with `run 'lnk init' first`.

## Status (`lnk status`)

`SyncService::status` calls `Git::status`, which:

1. Picks the default remote (`origin`, else the first one). If there is none, `remote` is the empty string.
2. Detects dirty state via `git status --porcelain`.
3. Resolves the upstream tracking branch via `rev-parse --abbrev-ref --symbolic-full-name @{u}`. Without an upstream, it compares with `<remote>/<current branch>` if that exists, else `<remote>/main`.
4. Counts ahead via `rev-list --count <upstream>..HEAD` (falls back to all-local-commits if the upstream branch doesn't exist remotely).
5. Counts behind via `rev-list --count HEAD..<upstream>`. Behind is always 0 when there is no upstream.

`StatusInfo { ahead, behind, remote, dirty }` is rendered by `src/cli/status.rs` through four branches: no remote (guides user to add a remote, shows local state), dirty (suggests commit or push), up-to-date (synced), or ahead/behind (suggests push/pull). When dirty or a remote exists, the display references the actual repo path so messages adapt when the repo is in a custom location via `LNK_HOME` or `XDG_CONFIG_HOME`.

## Diff (`lnk diff`)

`SyncService::diff(color)` runs `git diff HEAD --color=never|always` (or `git diff --cached` before the first commit) so both staged and unstaged changes of tracked files appear. Untracked files do not appear. It returns raw bytes which the CLI writes unchanged so that non-UTF-8 content survives. `--quiet` leaves only the exit code. An empty diff prints "No uncommitted changes".

## Push (`lnk push [message]`)

1. Refuse during a rebase, cherry-pick or revert, because the commit would land inside it. A rebase is detected by its state directories, not by `REBASE_HEAD`, which git keeps after a finished rebase.
2. Refuse if there are unmerged entries or `MERGE_HEAD` exists, so that conflict markers are never committed by `add -A`.
3. Refuse if there is no remote, before anything is committed.
4. If the working tree is dirty, `git add -A` then `git commit -m <message>`. The default message is `lnk: sync configuration files`.
5. `git push -u <remote> HEAD` (5-minute timeout).

The CLI prints the commit line only when a commit was made.

## Pull (`lnk pull [--host H]`)

1. `git pull` when the branch has an upstream, else `git pull <remote> <branch>` (5-minute timeout). Git's conflict output is part of the error.
2. `SyncService::restore_symlinks` walks the index for the active scope (common or host) and ensures `~/<relative_path>` is a symlink to the stored file, returning `RestoreInfo { restored, backed_up, missing, refused }`:
   - Record entries whose stored file doesn't exist in `missing`. Other access errors stop the command.
   - Record unsafe entries in `refused` (see [doctor](doctor.md#unsafe-entries)), together with entries that escape storage. The other entries are still restored.
   - Skip entries whose symlink already resolves to the expected target (`FileSystem::symlink_status` compares absolute paths after resolving relative targets against the link's directory).
   - Create the symlink's parent directory.
   - If `~/<relative_path>` exists and is a regular file or directory, rename it to `<path>.lnk-backup` (preserve user data, append relative path to `backed_up` list). If the backup path already exists, stop instead of overwriting it.
   - If it exists and is a stale symlink, remove it.
   - `FileSystem::create_relative_symlink(repo_item, symlink_path)` — relative symlink, append relative path to `restored` list. If this fails, the renamed file or the stale symlink is put back.

The CLI separates outcomes: if `restored` is non-empty, display the list of restored symlinks and any backup notice (files renamed to .lnk-backup), else display `All symlinks already in place` when nothing is missing or refused. Missing and refused entries are shown as warnings. When `--host` is set, the host name is included in messaging.

## List (`lnk list [--host H | --all]`)

`SyncService::list` returns the index entries for the active scope. The CLI has three modes:

- Default — common configuration only.
- `--host H` — that single host.
- `--all` — common, then every host found by enumerating `.lnk.*` files at the repo root, each rendered as its own section. A host whose index cannot be read is shown with the error, and the others are still listed. For each host section, the CLI emits a `lnk pull --host <host>` hint to guide restoration.

`lnk list` requires a Git repo at the repo path (same `ErrorKind::NotInitialized` check). The list does not verify that managed items still exist or that their symlinks are healthy — that's the job of `lnk doctor`.

## Restore-only path

`SyncService::restore_symlinks` is also called by `doctor` when fixing broken symlinks, so the `pull` and `doctor` paths converge on a single implementation. Tests around symlink validity, backup behavior, and stale-link replacement live in `tests/sync.rs` and nearby unit tests.
