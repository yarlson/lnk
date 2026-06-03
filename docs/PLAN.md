# lnk Go-to-Rust Migration Plan

## Goal

Replace the current Go implementation with a Rust CLI that preserves `lnk` user behavior, release shape, install paths, and safety guarantees while reducing future maintainability risk in mutation-heavy code paths.

User value: same `lnk` commands and dotfiles workflow, with a Rust codebase structured around explicit contracts for paths, host scope, git execution, filesystem mutation, index storage, and CLI output.

Target behavior: after cutover, `lnk` remains one binary named `lnk`; it still shells out to system `git`; it still manages the same `.lnk` and `.lnk.<host>` files; it still creates relative symlinks; and existing dotfiles repos continue working without migration.

## Evidence

- `README.md` defines public commands, flags, install paths, and the one-binary distribution contract.
- `docs/context/summary.md` states the product is a single Go CLI and names current layers: `cmd/` plus focused `internal/` collaborators behind `internal/lnk`.
- `docs/context/architecture.md` defines current dependency direction: `cmd -> lnk -> collaborators -> git/fs/lnkerror`.
- `docs/context/practices.md` defines invariants for output, errors, repo path resolution, atomic add/remove, symlink shape, git invocation, host scoping, tests, and CI gates.
- `docs/context/flows/*.md` define the behavior contracts for `init`, `add`, `rm`, `status`, `diff`, `push`, `pull`, `list`, `doctor`, and `bootstrap`.
- `go.mod` currently pins module `github.com/yarlson/lnk`, Go `1.25`, Cobra `v1.10.2`, and testify `v1.11.1`.
- `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `.github/workflows/validate.yml`, `.goreleaser.yml`, `Makefile`, and `install.sh` are Go-oriented today.
- `wc -l` found current large-file risks: `cmd/root_test.go` at 3022 lines, `internal/git/git.go` at 665 lines, and `internal/filemanager/filemanager.go` at 531 lines.
- `go test ./...` passed in the live checkout with 251 tests across 12 packages.
- Local Rust toolchain checked on 2026-06-03: `rustc 1.93.1` and `cargo 1.93.1`.
- crates.io checked on 2026-06-03 for likely direct dependencies: `clap 4.6.1`, `assert_cmd 2.2.2`, `camino 1.2.2`, and `owo-colors 4.3.0`.
- Official GoReleaser Rust build docs checked on 2026-06-03 (`https://www.goreleaser.com/customization/builds/rust/`): GoReleaser has Rust builder support, but release cutover must verify target installation and builder limitations before replacing the current Go release path.

## Non-Goals

- No user-visible command redesign.
- No `.lnk` index format change.
- No embedded git library.
- No daemon, server, background sync, config file, or template system.
- No new host-scope semantics.
- No rewrite of installer UX beyond what Rust artifact names require.
- No long-lived Go wrapper around the Rust binary.
- No broad docs rewrite outside docs that mention implementation language, build, release, or validation commands.

## Quality Bar

- Architecture boundary rule: Rust keeps the same ownership boundaries: CLI parsing/output, domain facade, index tracking, filesystem mutation, git subprocess, sync, doctor, bootstrap, and errors. CLI glue must not own business rules.
- File-size rule: no Rust source file should cross 500 lines without an explicit split; no integration test file should grow past 900 lines. Existing Go hotspots are warnings, not templates.
- Contract rule: model host scope, managed path, storage path, repo path, color mode, output mode, git timeout, and doctor result as explicit types or enums. Avoid stringly typed mode flags flowing across layers.
- Mutation rule: add/remove/pull/doctor must keep rollback and backup behavior local to mutation owners. No scattered cleanup branches in commands.
- Test rule: every phase keeps current Go tests passing until cutover and adds Rust behavior tests for the slice being ported. Final cutover removes Go tests only after equivalent Rust proof exists.
- Release rule: no release pipeline change lands without a local or CI-equivalent snapshot artifact check.

## Phases

### Phase 1: Rust Skeleton And Dual Gates

**Business value:** create a safe migration runway without weakening the shipping Go CLI.

**Implementation:** add `Cargo.toml`, `Cargo.lock`, `src/main.rs`, `src/cli/mod.rs`, `src/output/mod.rs`, and a minimal Rust binary named `lnk` that supports `--help` and `--version`. Keep Go source and Go release path authoritative. Add Rust-only `make` targets such as `rust-fmt`, `rust-lint`, `rust-test`, `rust-build`, and a combined `make rust-check`. Extend CI with Rust setup plus `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, and `cargo build --release`. Do not edit `.goreleaser.yml` yet.

**Acceptance criteria:**

- `cargo run -- --help` prints a valid `lnk` help surface.
- `cargo run -- --version` works and does not require Git metadata yet.
- `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, and `cargo build --release` pass.
- `go test ./...` still passes.
- CI runs Go and Rust checks side by side.

**Dependencies:** None.

**Review traps to avoid:**

- Do not start by porting all commands into one `main.rs`.
- Do not change install script, GoReleaser, or Homebrew before Rust artifacts exist.
- Do not add a Go-to-Rust wrapper; keep both implementations buildable during migration.

### Phase 2: Core Types, Errors, Output, And Repo Paths

**Business value:** preserve user-facing output and error behavior before mutating files.

**Implementation:** port the error model and output layer into Rust. Create modules for `error`, `output`, `paths`, and `config`. Represent color mode as `Auto | Always | Never`, emoji mode as explicit config, quiet mode as a writer property, and repo location as a `RepoPath` resolver with precedence `LNK_HOME > XDG_CONFIG_HOME/lnk > ~/.config/lnk`. Port `DisplayPath`, managed-path formatting, host storage path calculation, and current hostname lookup. CLI commands may still return "not implemented" for domain operations, but error rendering and global flags must use the final path.

**Acceptance criteria:**

- Unit tests cover repo path precedence, fallback when home is unavailable if injectable, host storage path, common storage path, managed path formatting, `NO_COLOR`, `--colors`, `--emoji`, `--no-emoji`, and `--quiet`.
- CLI error display renders message, optional path, and optional suggestion through one function.
- Invalid `--colors` returns a structured error.
- `cargo test` and `go test ./...` pass.

**Dependencies:** Phase 1.

**Review traps to avoid:**

- Do not let command handlers format arbitrary errors directly.
- Do not pass raw nullable strings for host scope or color mode across modules.
- Do not couple output rendering to business logic.

### Phase 3: Tracker, Filesystem, And Git Primitives

**Business value:** establish reliable low-level owners before command flows start mutating user data.

**Implementation:** port `.lnk` tracking into `tracker`, filesystem operations into `fs`, and git subprocess operations into `git`. `tracker` owns index file names, host storage root, sorted writes, dedupe, empty-file writes, and read tolerance for blank lines. `fs` owns validation, relative path calculation, relative symlink creation, symlink validation, moves, and backup renames. `git` owns all subprocess execution with short and long timeouts, repo working directory, lnk-repo detection by commit subjects, remote detection, status, diff, add, rm, commit, push, pull, clone, and upstream setup.

**Acceptance criteria:**

- Unit tests cover `.lnk` and `.lnk.<host>` read/write/add/remove behavior, sorting, dedupe, blank line tolerance, and zero-byte empty index.
- Filesystem tests use real tempdirs and real symlinks for relative link creation, validation, stale symlink detection, path escape rejection, and backup rename behavior.
- Git tests use real temp Git repos for init fallback behavior where practical, lnk repo detection, remote URL idempotency, status, diff, add, commit, and timeout error mapping where injectable.
- `cargo test` and `go test ./...` pass.

**Dependencies:** Phase 2.

**Review traps to avoid:**

- Do not hide path normalization in call sites; keep it in `paths`/`fs`.
- Do not return loose maps for status or git command results.
- Do not create a generic command runner that every module customizes with ad hoc args and timeout rules.

### Phase 4: Init And Bootstrap Vertical Slice

**Business value:** make fresh-machine setup work in Rust before broader sync or mutation flows.

**Implementation:** port the `init` and `bootstrap` domain services and CLI commands. `init` supports local repo creation, safe adoption of lnk repos, remote clone, `--force`, `--no-bootstrap`, remote upstream setup, host-config hint discovery from `.lnk.*`, and suggestions for unsafe existing content. `bootstrap` discovers only repo-root `bootstrap.sh`, chmods it to `0755`, runs it with `bash` from the repo path, and passes stdio through directly.

**Acceptance criteria:**

- Integration tests cover `lnk init`, existing lnk repo adoption, existing non-lnk Git repo rejection, remote clone, clone refusal with existing managed content, forced clone, automatic bootstrap success, automatic bootstrap failure warning without clone rollback, `--no-bootstrap`, and manual `lnk bootstrap`.
- CLI output covers next-step hints and no-bootstrap/no-script paths.
- `cargo test` and `go test ./...` pass.

**Dependencies:** Phase 3.

**Review traps to avoid:**

- Do not let CLI code decide whether a repo is safe to adopt.
- Do not parse or sandbox bootstrap scripts.
- Do not add per-host bootstrap behavior.

### Phase 5: List, Status, Diff, Push, Pull, And Restore

**Business value:** port read/sync operations before high-risk add/remove mutations.

**Implementation:** port `syncer` and related CLI commands for `list`, `status`, `diff`, `push`, and `pull`. Preserve no-remote status behavior, dirty/ahead/behind rendering, `diff --quiet` exit-only mode, color forwarding to `git diff`, `push` auto-stage/commit behavior, `git push -u origin HEAD`, `pull` followed by restore symlinks, backup-to-`.lnk-backup`, stale symlink replacement, and host-specific list/pull. Keep `RestoreSymlinks` as a shared domain method for later doctor use.

**Acceptance criteria:**

- Integration tests cover no-remote status, dirty status, ahead/behind counts with temp remotes, diff output and quiet exit codes, push with and without dirty changes, pull restore, existing real-file backup, stale symlink replacement, host-specific pull, default list, `--host`, and `--all`.
- `RestoreInfo` has typed `restored` and `backed_up` fields and no nullable mode flags.
- `cargo test` and `go test ./...` pass.

**Dependencies:** Phase 4.

**Review traps to avoid:**

- Do not duplicate restore logic between pull and doctor.
- Do not merge common and host scopes in list/pull internals.
- Do not let quiet mode suppress exit codes or domain errors.

### Phase 6: Add And Remove Mutations

**Business value:** port the highest-risk user-file mutation path with rollback guarantees intact.

**Implementation:** port `add`, `add --recursive`, `add --dry-run`, `rm`, and `rm --force`. Keep the existing three-phase batch add model: validate all, process all with rollback stack, then stage and commit once. Preserve single-file output, multi-file truncation after five entries, dry-run full listing, recursive progress only for terminals above threshold, relative symlinks, host storage, duplicate rejection, commit message shapes, normal remove restoration, and force-remove cleanup-only semantics.

**Acceptance criteria:**

- Integration tests cover single add, multi add one-commit behavior, duplicate add rejection before mutation, recursive add file collection, dry-run no mutation, host add, rollback after symlink/index/git failure where injectable, normal remove restoration, remove refusal for unmanaged paths, force remove when symlink is absent, and host remove.
- Tests assert user files are preserved or restored after failures.
- `cargo test` and `go test ./...` pass.

**Dependencies:** Phase 5.

**Review traps to avoid:**

- Do not spread rollback actions across CLI, fs, tracker, and git.
- Do not mix validation and mutation in the batch-add validation phase.
- Do not weaken symlink ownership checks for remove.

### Phase 7: Doctor And Health Repair

**Business value:** complete operational safety and recovery behavior in Rust.

**Implementation:** port `doctor --dry-run` and `doctor` fix behavior. `doctor` scans exactly one scope per invocation, detects invalid entries that escape storage or lack stored files, detects broken symlinks through shared restore validation, uses `RestoreSymlinks` for repairs, prunes invalid index entries in one rewrite, commits `lnk: cleaned N invalid entry|entries`, and reports backed-up files separately.

**Acceptance criteria:**

- Integration tests cover dry-run no mutation, invalid missing storage entry, path escape entry, broken symlink repair, existing real-file backup during repair, no-issue path, invalid-entry prune commit message singular/plural, and host-scope isolation.
- `doctor` uses the same restore implementation as `pull`; no duplicated symlink repair loop.
- `cargo test` and `go test ./...` pass.

**Dependencies:** Phase 6.

**Review traps to avoid:**

- Do not add `doctor --all`.
- Do not fix invalid entries if symlink restoration already failed.
- Do not let path escape checks differ from tracker/fs rules.

### Phase 8: Parity Hardening And Go Reference Freeze

**Business value:** prove the Rust CLI can replace Go without user-visible regression.

**Implementation:** add parity tests and fixtures that exercise the full command matrix through the Rust binary. Where valuable, run the Go binary as a reference only inside tests that compare filesystem state, git commit subjects, index content, symlink targets, exit codes, and important output branches. Freeze Go implementation to bug fixes only. Update docs that describe current behavior only if tests expose drift.

**Acceptance criteria:**

- Rust integration tests cover every command and global option in `README.md`.
- Fresh repo smoke: `lnk init`, `lnk add`, `lnk push`, clone elsewhere, `lnk pull`, `lnk doctor --dry-run`.
- Host smoke: `lnk add --host`, `lnk list --all`, `lnk pull --host`.
- Bootstrap smoke: clone repo with `bootstrap.sh`, auto-run, manual run.
- Output smoke: `--colors always|never`, `NO_COLOR`, `--emoji`, `--no-emoji`, `--quiet`.
- `cargo test`, `cargo test --release` if timing-sensitive tests warrant it, and `go test ./...` pass.

**Dependencies:** Phase 7.

**Review traps to avoid:**

- Do not compare every byte of colorful output when behavior only requires message semantics.
- Do not preserve Go bugs by accident; classify parity mismatches as "intentional fix" only with a named test and docs update.
- Do not keep reference tests after Go source is removed unless they are converted to static fixtures.

### Phase 9: Release Pipeline Cutover

**Business value:** ship Rust artifacts through the existing install and release channels.

**Implementation:** replace Go release wiring with Rust release wiring after validating tool support. Preferred first check: try adapting existing GoReleaser to Rust because current releases, checksums, archives, GitHub release text, and Homebrew tap updates already live there. If GoReleaser Rust support cannot satisfy the current artifact matrix cleanly, choose a Rust-native release tool in a separate decision record before implementation. Update `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `.github/workflows/validate.yml`, `.goreleaser.yml` or its replacement, `Makefile`, `.gitignore`, `install.sh`, and `README.md` install/build instructions. Keep artifact names compatible with `install.sh`: `lnk_<OS>_<arch>.tar.gz` containing binary `lnk`.

**Acceptance criteria:**

- Local or CI-equivalent snapshot build creates Linux, macOS, and Windows amd64/arm64 artifacts, with Windows arm64 excluded only if explicitly preserved from current release behavior.
- Archive names remain compatible with `install.sh` or `install.sh` is updated and tested against snapshot artifact names.
- Homebrew formula test still runs `system "#{bin}/lnk --version"`.
- CI validates Rust fmt, clippy, tests, build, and release snapshot.
- Release workflow no longer sets up Go unless a selected release tool still requires it.

**Dependencies:** Phase 8.

**Review traps to avoid:**

- Do not edit installer URLs without verifying artifact names.
- Do not remove checksum or Homebrew publication behavior.
- Do not leave validate workflow watching only Go paths.

### Phase 10: Go Removal And Docs Alignment

**Business value:** finish the migration and remove dual-stack maintenance cost.

**Implementation:** delete Go source, Go module files, Go-specific lint config, and Go-only release references after Rust release snapshot passes. Keep docs/context files but update language from Go to Rust and preserve behavior contracts. Update `README.md`, `docs/context/summary.md`, `docs/context/architecture.md`, `docs/context/practices.md`, `docs/context/platform.md`, and any flow docs that name Go package paths. Replace old package references with Rust module names. Keep `docs/context/flows/*.md` behavior-focused.

**Acceptance criteria:**

- `rg -n "Go|Cobra|testify|go test|gofmt|go vet|golangci|go install|go.mod|cmd/|internal/" README.md docs Makefile .github .goreleaser.yml install.sh .gitignore` returns only intentional historical or release-tool mentions.
- `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, and release snapshot pass.
- `go test ./...` is no longer part of validation because no Go package remains.
- `git status --short` contains only planned migration files.

**Dependencies:** Phase 9.

**Review traps to avoid:**

- Do not delete behavior docs just because package names changed.
- Do not leave stale Go install instructions.
- Do not keep orphaned CI cache, lint, or release config.

## Structural Traps

- Giant Rust tests: current `cmd/root_test.go` is 3022 lines. Rust integration tests must be split by behavior flow: `tests/init.rs`, `tests/add_remove.rs`, `tests/sync.rs`, `tests/doctor.rs`, `tests/bootstrap.rs`, and `tests/output.rs`.
- Giant git wrapper: current `internal/git/git.go` is 665 lines. Rust should split command execution, status parsing, remote/upstream logic, and repo detection if one module grows beyond reviewable size.
- Mutation spaghetti: add/remove rollback must stay owned by one mutation service with explicit rollback actions.
- Host-scope drift: common and host scopes share mechanics but not state. Use a `Scope` type instead of repeatedly branching on an empty host string.
- Output leakage: commands should choose messages, not color mechanics, terminal detection, or error display internals.
- Release mismatch: Rust artifact names must match installer and Homebrew expectations before Go release path is removed.
- Docs drift: context docs currently name Go packages as architecture truth. Each phase that changes package paths must update docs or defer docs to Phase 10 with explicit stale-marker discipline.

## Plan Review

- **Phase sizing:** pass. Each phase has one reviewable outcome and concrete commands/tests.
- **Dependency order:** pass. Low-level contracts land before setup, setup before sync, sync before high-risk mutations, release after parity.
- **Architecture:** pass. Canonical owners are named and CLI/domain/leaf boundaries stay explicit.
- **Validation:** pass. Every phase has concrete checks; mutation phases require real filesystem/git integration tests.
- **Docs impact:** pass. Plan names affected docs and defers implementation-language doc cleanup to cutover, while behavior docs remain source of truth.
