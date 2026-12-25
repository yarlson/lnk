# lnk — Project Summary

## What

`lnk` is a Git-native dotfiles manager distributed as a single Rust CLI. It moves user-selected files into a Git-managed repository, leaves relative symlinks behind in their original location, and uses normal Git operations (push, pull, diff, status) for synchronization across machines. A plain text `.lnk` index records which files are managed; per-host configurations are tracked in parallel `.lnk.<host>` indexes with a sibling `<host>.lnk/` storage directory.

## Architecture

Single Rust binary with three layers:

- `src/cli/` — clap CLI parsing, global flag handling, command dispatch, and command-specific output rendering.
- `src/output/` and `src/config.rs` — structured output style, colors, emoji, and quiet mode.
- `src/*.rs` domain modules — focused services for init, mutation, sync, doctor, bootstrap, tracking, paths, filesystem work, git subprocesses, and errors.

A single error type (`error::LnkError`) carries a stable kind, message, optional path, and optional suggestion; the CLI renders these uniformly via `output::render_error`.

## Core Flow

1. `lnk init [-r url]` — create or clone the repo at `LNK_HOME` / `XDG_CONFIG_HOME/lnk` / `~/.config/lnk`. With `-r`, automatically locate and run `bootstrap.sh` unless `--no-bootstrap`.
2. `lnk add <files>` — validate, move into the repo, create a relative symlink in place, append to the `.lnk` index, stage, and commit. Multi-file and recursive variants commit atomically with rollback on any failure.
3. `lnk push [msg]` / `lnk pull` — `push` stages-all + commits dirty changes then pushes `HEAD` to the default remote; `pull` does `git pull` then walks the `.lnk` index to recreate any missing or stale symlinks.
4. `lnk doctor [--dry-run]` — find invalid index entries (paths missing in storage) and broken symlinks, then fix them.

## System State

- One deployable artifact: the `lnk` binary.
- Repository state is on the user's filesystem: a single Git working tree at the configured repo path, plus `~/<relative paths>` symlinks pointing into it.
- No daemon, no server, no network state beyond the user's Git remote.

## Capabilities

- Add files or directories, individually or recursively, with dry-run preview.
- Per-host configurations via `--host` (mutually exclusive index + storage namespace).
- Bootstrap script (`bootstrap.sh`) discovery and execution on clone or on demand.
- Sync status (ahead/behind/dirty/no-remote), uncommitted diff, commit and push, pull and re-link. Handles repositories with no remote configured by showing local state and guiding the user to add a remote.
- Health checks: detect and repair broken symlinks and stale index entries.
- Backs up pre-existing real files at symlink destinations to `<path>.lnk-backup` instead of overwriting on `pull`; if the backup path already exists, restore stops rather than replacing it. Reports both restored symlinks and backed-up files separately.
- Shell completion scripts via `lnk completion <shell>` (bash, zsh, fish, PowerShell, elvish).
- Output controls: `--colors auto|always|never`, `--emoji` / `--no-emoji`, `--quiet`/`-q`, plus `NO_COLOR` env.

## Tech Stack

- Rust 1.93.1 for the released CLI.
- clap for Rust CLI parsing, clap_complete for shell completion scripts.
- System `git` invoked as a subprocess (with timeouts).
- GoReleaser for Rust cross-platform binary releases (static musl Linux and macOS amd64/arm64, Windows amd64) and Homebrew tap publishing.
- GitHub Actions for Rust CI, release snapshot validation, release on tag push, and PR validation of the GoReleaser config.
