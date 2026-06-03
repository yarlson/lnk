# Init Flow

Entry point: `src/cli/init.rs` → `init::InitService::init`.

## Without a remote (`lnk init`)

1. Create the repo directory.
2. If a `.git` already exists:
   - `Git::is_lnk_repository()` → adopt silently and return.
   - Otherwise return `ErrorKind::GitRepoExists` with a suggestion to back up the existing repo.
3. Else `git init -b main` (Git 2.28+); on failure, fall back to `git init` followed by `git symbolic-ref HEAD refs/heads/main`.

The user lands with an empty Git repo at the repo path and is prompted to `lnk add <file>` next.

## With a remote (`lnk init -r <url>`)

1. If the repo path already contains `.lnk` or `.lnk.*` files (`has_user_content`), refuse with `ErrorKind::ManagedFilesExist` unless `--force`. The error suggests `lnk pull` instead.
2. `Git::clone_repo(url)`:
   - Remove the repo path to ensure a clean clone target.
   - `git clone <url> <repo_path>` from the parent directory (5-minute timeout).
   - Set upstream: try `branch --set-upstream-to=origin/main main`, else `origin/master master`, else best-effort `origin/HEAD`.
3. Unless `--no-bootstrap`, `BootstrapRunner::find_script()` looks for `bootstrap.sh` at the repo root and runs it via `bash bootstrap.sh` with the user's stdio. A bootstrap failure is reported but does not undo the clone — the user is told to retry with `lnk bootstrap`.
4. The CLI prints next-step hints:
   - `lnk pull` to restore common symlinks.
   - `lnk pull --host <host>` for each discovered host (enumerated via `init::host_configs` by listing `.lnk.*` files).
   - `lnk add <file>` to start managing new files.

## Adopting an existing remote on a fresh repo

`Git::add_remote(name, url)` (used in tests / scripted setups) forwards to `git remote add`, but is idempotent: if the remote already points at the same URL it returns ok; if it points at a different URL it errors with both URLs in the message.

## Failure handling

- Git failures map to `ErrorKind::Git` with git stderr attached as the suggestion when available.
- Timeouts map to `ErrorKind::GitTimeout`.
