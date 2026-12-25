# Terminology

- **repo path** — the on-disk directory holding the Git working tree. Resolved as `LNK_HOME` if set, else `XDG_CONFIG_HOME/lnk`, else `~/.config/lnk`.
- **managed item** — a path (file or directory) that lnk has moved into the repo path and replaced with a symlink. Identified by its path relative to the user's home directory.
- **`.lnk` file** — plain-text, newline-separated index of managed items for the common (non-host) configuration. Lives at the root of the repo path.
- **`.lnk.<host>` file** — same format as `.lnk` but for a host-specific configuration. Each host has its own independent index.
- **host storage path** — directory inside the repo where host-specific managed items are stored. For host `H`, this is `<repo>/H.lnk/`. For the common configuration, it is the repo root itself.
- **common configuration** — managed items shared across all machines, indexed by `.lnk` and stored at the repo root.
- **host-specific configuration** — managed items scoped to a named host, indexed by `.lnk.<host>` and stored under `<host>.lnk/`. A host name is supplied with `--host`/`-H`, is opaque to lnk, and must be usable as a file name (see [repo-layout](repo-layout.md#hostname-discovery)).
- **relative path** — the home-relative path used both as the index entry and as the path under host storage. Paths outside `$HOME` cannot be added (see [entries from the Go version](flows/add-remove.md#entries-from-the-go-version)).
- **lnk repository** — a Git repository that has no commits, has only commit subjects that begin with `lnk:`, or has a `.lnk` / `.lnk.<host>` file. This is how `lnk init` decides an existing Git directory is safe to adopt vs. error.
- **lnk-style commit** — a commit whose message starts with `lnk:` (e.g., `lnk: added .vimrc`, `lnk: removed .bashrc`, `lnk: cleaned 2 invalid entries`).
- **bootstrap script** — `bootstrap.sh` at the repo path. Runs automatically after `lnk init -r <url>` unless `--no-bootstrap`, and on demand via `lnk bootstrap`.
- **dirty** — the working tree has uncommitted changes (`git status --porcelain` is non-empty).
- **ahead / behind** — local commits not yet on the upstream tracking branch / upstream commits not yet local.
- **invalid entry** — a path listed in `.lnk`/`.lnk.<host>` that no longer corresponds to a stored file in the repo, or that escapes the storage path (`..` or absolute). Cleaned by `lnk doctor`.
- **broken symlink** — a managed item that exists in storage but whose `~/<relative path>` is not a symlink pointing at the stored file. Repaired by `lnk doctor` and by `lnk pull`.
- **unsafe entry** — an entry whose repair could damage the lnk repository, or reach outside storage or the home directory. Reported by `lnk doctor` and `lnk pull`, never repaired.
- **`.lnk-backup` file** — file or directory renamed from `~/<relative path>` when `lnk pull` finds a regular file/directory where a symlink should exist. Preserves user data instead of overwriting; an existing backup blocks restore instead of being replaced.
- **RestoreInfo** — return type of `SyncService::pull` and `SyncService::restore_symlinks`. Lists relative paths: `restored` (symlinks created), `backed_up` (pre-existing files renamed to `.lnk-backup`), `missing` (tracked but absent from storage) and `refused` (unsafe entries).
