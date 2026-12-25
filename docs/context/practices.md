# Practices

Conventions and invariants that are enforced by code or test, not aspirational style.

## Error model

- All user-facing errors use `error::LnkError` with a stable `ErrorKind`, message, optional path, and optional suggestion.
- The CLI surfaces errors only through `output::render_error`, which renders the path and suggestion uniformly with emoji/color settings.
- clap formats parse errors, and `--quiet` suppresses them too; service and execution errors go through the structured writer.

## Output

- All formatted output flows through `output::Writer` and `output::Message`, never direct stdout/stderr writes except clap parse errors and bootstrap script stdio. `lnk diff` writes git's bytes unchanged. `lnk completion` writes its script even with `--quiet`.
- Color is decided by `--colors auto|always|never` plus a non-empty `NO_COLOR` (env wins only in `auto` mode).
- `--emoji` and `--no-emoji` are mutually exclusive (enforced via clap conflicts).
- `--quiet`/`-q` suppresses all `Writer` output; the only signal is the exit code. `lnk completion` is the exception.
- Auto-detection of TTY happens at command execution when building `OutputStyle`; explicit flags pin the config.
- Progress updates with carriage-return redraws only appear when stdout is a terminal. In piped or redirected contexts, progress text is omitted entirely to prevent log corruption.

## Path display

- **Storage paths** shown in CLI output use `paths::ManagedPathContext::display_storage_path_for` to ensure consistent formatting across commands. The context computes the storage location (accounting for host scoping), then displays it home-relative (with `~`).
- **Source paths** in preview and batch output use `paths::display_source_path` to render home-relative paths (~/dir/file), allowing files with identical basenames in different directories to remain disambiguated. Falls back to the original input on path resolution failure.
- When listing many files in batch output, only the first 5 entries are shown in detail, followed by "... and N more files" to keep output compact and readable.

## Repo-path resolution

- Order is fixed: `LNK_HOME` env > `XDG_CONFIG_HOME/lnk` > `~/.config/lnk`. If the home directory is unavailable, the path falls back to `./lnk`.
- Commands always resolve `paths::RepoPath::from_env()`; never inline a default path.

## Add/remove are atomic

- `MutationService::add` executes in three phases (validate → process → git commit). Any failure rolls back all completed steps in reverse order, including the index file and the git index.
- `rm` restores the same three states (symlink, `.lnk`, git index) when its commit fails.
- Index files are replaced atomically (temporary file plus rename).
- The unit of atomicity is one git commit per CLI invocation. Multi-file `add` produces a single commit (`lnk: added N files` / `lnk: added N files recursively`), not one per file.
- `MutationService::remove` refuses to act unless the path is a symlink whose target matches the expected repo path; this is enforced through `FileSystem::symlink_status`.

## Data safety

- `add` and `rm` only accept paths inside the home directory, with symlinked parents resolved. Anything else is a filesystem error. The one exception: `rm` also removes [entries the Go version created](flows/add-remove.md#entries-from-the-go-version) for other paths.
- No command follows a symlink inside the repository to reach a stored file. `pull` and `doctor` do not write through a symlink that leaves the home directory.
- Nothing is deleted before its replacement exists: clone goes to a temporary sibling first, and a cross-filesystem move copies before it removes.
- `rm --force`, `pull` and `doctor` never remove or overwrite the lnk repository or a parent of it.

## Symlink shape

- Symlinks created by lnk are **relative**. This keeps the repo portable across home-directory locations.
- `pull`/`doctor` validate symlinks by resolving the target and comparing absolute paths to the expected stored file.
- On `pull`, if `~/<relative path>` exists as a real file or directory (not a symlink), it is renamed to `<path>.lnk-backup` rather than removed. If that backup path already exists, the restore fails rather than overwriting it. Stale symlinks are removed.

## Git invocation

- All git operations go through `git::Git`, which runs system `git` with a timeout: 30s for local operations, 5m for clone/push/pull.
- Git runs without inherited `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE` and similar variables, so it always works on the lnk repository.
- When a process started by a hook keeps git's output open, lnk stops reading at the timeout and uses git's exit status.
- Git runs with `LC_ALL=C` and no stdin. When lnk's stdin is not a terminal, lnk also sets `GIT_TERMINAL_PROMPT=0`, so git fails instead of asking for credentials. When it is a terminal, git can prompt on it, and an exported `GIT_TERMINAL_PROMPT` applies.
- Paths given to `git add`, `rm` and `reset` are literal (`--literal-pathspecs`).
- Remote operations use `origin`, or the first remote when there is no `origin`.
- `Git::is_lnk_repository` decides whether init adopts an existing `.git`; see [repo-layout](repo-layout.md#repo-detection-rules).
- Commit subjects follow `lnk: <action> <object>` (e.g., `lnk: added .vimrc`, `lnk: removed .bashrc`, `lnk: cleaned N invalid entries`, `lnk: sync configuration files`).
- If `user.name` / `user.email` are unset in the repo, `Git::ensure_git_config` writes `Lnk User` / `lnk@localhost` so commits never fail on a fresh machine.

## Host scoping

- Host scoping is a runtime choice (`HostScope::Host`), not a state. CLI command handlers construct services with the active host scope.
- `HostScope::Common` means common configuration; collaborators that need to choose between `.lnk` vs `.lnk.<host>` and root vs `<host>.lnk/` ask `Tracker` (`lnk_file_name`, `host_storage_path`).
- Common and host configurations never share state: separate index files, separate storage roots.

## Testing

- Unit tests live next to the Rust code they exercise; integration tests live under `tests/` split by behavior flow.
- Tests use real git, real filesystem, and real symlinks — there is no mocking of git or filesystem behavior.

## CI gates

- `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, `cargo build --release`, and `goreleaser release --snapshot --clean` must pass before merge.
- Releases are tag-driven (`v*`) and run GoReleaser end-to-end with the Homebrew tap token.
