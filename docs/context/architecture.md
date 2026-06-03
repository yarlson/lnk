# Architecture

`lnk` is a single Rust binary. The CLI layer in `src/cli/` translates clap arguments into focused domain services under `src/`.

## Layering

```
src/main.rs
  └── src/cli/                    clap commands, command output, error display
        ├── src/init.rs           init / clone / remote / detect lnk repo
        ├── src/mutate.rs         add / remove (move + symlink + git, with rollback)
        ├── src/sync.rs           status / diff / push / pull / list / restore symlinks
        ├── src/doctor.rs         find + fix invalid entries and broken symlinks
        ├── src/bootstrap.rs      find + run bootstrap.sh
        ├── src/tracker.rs        .lnk index file (read/write/add/remove)
        ├── src/git/              subprocess git wrapper with timeouts
        ├── src/fs.rs             filesystem ops (validate / move / symlink)
        ├── src/paths.rs          repo paths, host scope, display paths
        ├── src/config.rs         color, emoji, and quiet settings
        ├── src/output/           structured output rendering
        └── src/error.rs          single LnkError wrapper + error kinds
```

Dependency direction is one-way: `cli → domain services → {git, fs, tracker, paths, error}`. CLI glue owns parsing and presentation; domain modules own behavior and filesystem/Git mutation rules.

## Domain services

The CLI resolves `RepoPath`, `HostScope`, and `CliSettings`, then constructs the service for the active command. Public service types are small and behavior-focused:

- `init::InitService`
- `mutate::MutationService`
- `sync::SyncService`
- `doctor::DoctorService`
- `bootstrap::BootstrapRunner`

## Collaborator responsibilities

- **init::InitService** — creates the repo directory, decides whether an existing `.git` is an lnk repo (zero commits or all commits start with `lnk:`), runs `git init -b main` (or `init` + `symbolic-ref`), or clones a remote and reports discovered host configs. Errors with a clear suggestion when there is pre-existing user content unless `--force`.
- **tracker::Tracker** — owns the `.lnk` / `.lnk.<host>` file: read, append (sorted), remove, write. Also resolves the host storage path (`<repo>` for common, `<repo>/<host>.lnk` for host).
- **mutate::MutationService** — `add`, recursive add, dry-run preview, normal remove, and force remove. Add runs three phases: validate → process (move + symlink + track) → git stage + commit. Each processed file records rollback data; failures unwind in reverse.
- **sync::SyncService** — git-status-derived `status`, `diff`, `push` (auto-stages-all + commits if dirty, then pushes with `-u origin HEAD`), `pull` (git pull then restore symlinks), `list`, and restore symlinks (creates missing/wrong symlinks, backs up real files to `.lnk-backup`).
- **doctor::DoctorService** — `preview` and `fix` for two issue classes: invalid index entries (path missing in storage, or escapes storage root) and broken symlinks at `~/<relative path>`. Fix delegates symlink repair to `SyncService` and prunes invalid entries from the index with a single `lnk: cleaned N invalid entr(y|ies)` commit.
- **bootstrap::BootstrapRunner** — locates `bootstrap.sh` at the repo root, `chmod 0755`, runs `bash bootstrap.sh` with inherited stdio.
- **git::Git** — every git subprocess used by the rest of the code. All commands run with `current_dir = repo_path` and explicit short or long timeout. Timeout expiry maps to `LnkError::git_timeout`.
- **fs::FileSystem** — validates files for add, checks symlink state for remove/restore, moves paths, creates relative symlinks, and performs `.lnk-backup` renames.

## CLI layer

- `src/cli/mod.rs` builds the root command, registers persistent flags (`--colors`, `--emoji`, `--no-emoji`, `--quiet`/`-q`), and dispatches subcommands.
- `src/cli/{init,mutate,sync,doctor,bootstrap}.rs` contain command-specific argument definitions, service calls, and output selection.
- `src/output/mod.rs` defines `Writer`, `Message`, and `render_error`. `Writer` owns quiet suppression and write-error capture.
- `config::CliSettings` and `config::CliConfig` model final output settings. Color auto-detection uses `NO_COLOR` and terminal detection at command execution time.
- `output::render_error` is the single error rendering path; `cli::run` calls it for any `execute_matches` error.
- The Rust CLI uses `LNK_VERSION` at compile time when GoReleaser builds release artifacts, falling back to the Cargo package version for local builds.
