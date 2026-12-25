# Storage Layout and Tracking Model

## On-disk shape

The repo path (`LNK_HOME` / `XDG_CONFIG_HOME/lnk` / `~/.config/lnk`) is a normal Git working tree. Inside it:

```
<repo>/
├── .git/                    # standard git directory
├── .lnk                     # index of common managed items
├── .lnk.work                # index of host "work" managed items (one per host)
├── <home-relative paths>    # storage for common managed items (e.g. .vimrc, .config/nvim/init.lua)
├── work.lnk/                # storage root for host "work"
│   └── <home-relative paths>
├── laptop.lnk/
│   └── ...
└── bootstrap.sh             # optional, see flows/bootstrap.md
```

The repo path itself doubles as the storage root for **common** items. There is no `common.lnk/` directory; common files live at the repo root alongside the index files.

## Index file format (`.lnk` / `.lnk.<host>`)

- Plain text, UTF-8, one path per line, newline-terminated. Spaces are part of the name; only a trailing `\r` is dropped on read. Names with line breaks are refused. `/` is the separator on every platform.
- Each entry is a path relative to the user's home directory (e.g. `.vimrc`, `.config/nvim/init.lua`). Paths outside `$HOME` cannot be added. An index from the Go version can still list them, and [`lnk rm` removes them](flows/add-remove.md#entries-from-the-go-version).
- The list is sorted on every write; duplicates are deduplicated on add. Empty lines are tolerated on read but not produced.
- An empty index file (after removing the last entry) is written as zero bytes (no trailing newline).
- The same relative path can appear in `.lnk` and in any number of `.lnk.<host>` files independently — common and host scopes are not merged.

## Where a managed item is stored

For a managed item with relative path `R`:

- Common scope: `<repo>/R`
- Host scope `H`: `<repo>/H.lnk/R`

The corresponding symlink in the user's environment is always `~/R`, regardless of scope. Switching the active host means switching which file `~/R` points to — only one of common or host can own a given path on a given machine at a time, since both target the same symlink location.

## Git path of a managed item

Git stages the storage path, not the home-relative path:

- Common: `git add R`
- Host `H`: `git add H.lnk/R`

The index file is staged as `.lnk` or `.lnk.<host>`.

## Hostname discovery

- lnk does not discover the hostname. `--host` is an opaque user-supplied host label; it must not be empty, contain path separators, `:` or control characters, or end like an editor swap or backup file (`.swp`, `~`). Users typically run `lnk pull --host $(hostname)` after `lnk pull` on a fresh machine.
- `tracker::host_configs` enumerates hosts from the `.lnk.*` files at the repo root, skipping directories and editor swap or backup files (used by `lnk list --all` and `lnk init -r`).

## Reserved names

`add` refuses `.git` in any scope. In the common scope it also refuses `.lnk`, `.lnk.*`, `*.lnk` at the top level, and `~/bootstrap.sh`, because they would collide with the repository layout.

## Repo-detection rules

`Git::is_lnk_repository` decides whether an existing `.git` directory is safe to adopt during `lnk init`:

A repository is adopted if any of these is true:

- It has no commits.
- Every commit subject starts with `lnk:`.
- It has a `.lnk` or `.lnk.<host>` file.

Otherwise `lnk init` errors with `ErrorKind::GitRepoExists`.

`lnk init -r <url>` has a stricter rule: `InitService::has_existing_content` refuses a repo path that is a file, a symlink, or a directory with any entry, unless `--force`.
