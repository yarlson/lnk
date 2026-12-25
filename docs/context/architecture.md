# Architecture

`lnk` is a single Rust binary. The CLI layer in `src/cli/` translates clap arguments into focused domain services under `src/`.

## Layering

```
src/main.rs
  └── src/cli/                    clap commands, command output, error display
        ├── src/init.rs           init / clone / remote / detect lnk repo
        ├── src/mutate/           add / remove (validate, move + symlink + git)
        ├── src/sync.rs           status / diff / push / pull / list / restore symlinks
        ├── src/doctor.rs         find + fix invalid entries and broken symlinks, report unsafe ones
        ├── src/rollback.rs       failed undo steps, added to the original error
        ├── src/bootstrap.rs      find + run bootstrap.sh
        ├── src/tracker.rs        .lnk index file (read/write/add/remove)
        ├── src/git/              subprocess git wrapper with timeouts
        ├── src/fs/               symlinks, moves, path identity and containment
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

- **init::InitService** — creates the repo directory, decides whether an existing `.git` is an lnk repo (see [repo-layout](repo-layout.md#repo-detection-rules)), runs `git init -b main` (or `init` + `symbolic-ref`), or clones a remote and reports discovered host configs. Refuses to clone over any existing content unless `--force`.
- **tracker::Tracker** — owns the `.lnk` / `.lnk.<host>` file: read, append (sorted), remove, write. Also resolves the host storage path (`<repo>` for common, `<repo>/<host>.lnk` for host).
- **mutate::MutationService** — `add` (`AddMode::AsGiven` or `AddMode::Recursive`), dry-run preview, normal remove, and force remove. `validate.rs` holds the read-only checks, `add.rs` and `remove.rs` the changes and their rollback.
- **sync::SyncService** — git-status-derived `status`, `diff`, `push` (refuses a missing remote, unresolved conflicts and an unfinished rebase, cherry-pick or revert; stages all and commits if dirty, then pushes `HEAD` with `-u` to the default remote), `pull` (git pull then restore symlinks), `list`, and restore symlinks (creates missing/wrong symlinks, backs up real files to `.lnk-backup`).
- **doctor::DoctorService** — `preview` and `fix` for three issue classes: invalid index entries (path missing in storage, or escapes storage root), broken symlinks at `~/<relative path>`, and unsafe entries (repair could damage the repository or leave storage or the home directory). Unsafe entries are only reported, and make a fix run exit non-zero. Fix delegates symlink repair to `SyncService` and prunes invalid entries from the index with a single `lnk: cleaned N invalid entr(y|ies)` commit.
- **bootstrap::BootstrapRunner** — locates the regular file `bootstrap.sh` at the repo root and runs `bash bootstrap.sh`, without changing its mode. `ScriptOutput` selects inherited or discarded stdout/stderr.
- **git::Git** — every git subprocess used by the rest of the code (`command.rs` runs them, `remote.rs` and `clone.rs` hold remote and clone operations). Commands run in `repo_path` (clone runs in the caller's directory) with an explicit short or long timeout. Timeout expiry maps to `LnkError::git_timeout`.
- **fs::FileSystem** — validates files for add, checks symlink state for remove/restore, moves paths (with a copy fallback across filesystems), creates relative symlinks, and performs `.lnk-backup` renames. `fs/locate.rs` answers where a path really is; `fs/transfer.rs` does the cross-filesystem move.

## CLI layer

- `src/cli/mod.rs` builds the root command, registers persistent flags (`--colors`, `--emoji`, `--no-emoji`, `--quiet`/`-q`) and `-v`/`--version`, prints help for a bare `lnk`, and dispatches subcommands.
- `src/cli/{init,mutate,list,status,sync,doctor,bootstrap}.rs` contain command-specific argument definitions, service calls, and output selection.
- `src/cli/completion.rs` generates the shell completion script from the root command with `clap_complete`. It calls no domain service.
- `src/output/mod.rs` defines `Writer`, `Message`, and `render_error`. `Writer` owns quiet suppression and write-error capture.
- `config::CliSettings` and `config::CliConfig` model final output settings. Color auto-detection uses `NO_COLOR` and terminal detection at command execution time.
- `output::render_error` is the single error rendering path; `cli::run` calls it for any `execute_matches` error.
- The Rust CLI uses `LNK_VERSION` at compile time when GoReleaser builds release artifacts, falling back to the Cargo package version when it is unset or empty.
