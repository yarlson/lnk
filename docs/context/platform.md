# Build, Release, and CI

## Local build

- `Cargo.toml` builds the released Rust binary named `lnk`; `make build` produces `target/release/lnk`.
- `make check` runs `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, and `cargo build --release`.
- `make` passes `LNK_VERSION` from `git describe` to the release build unless it is already set, and `make install` honors `CARGO_TARGET_DIR`.
- `make goreleaser-snapshot` runs the local release snapshot gate and writes archives/checksums under `dist/`. `make goreleaser-check` accepts a valid configuration with deprecated options (`brews`) and prints a warning.

## Install paths

- One-shot install script: `install.sh` (also published via `curl | bash` from the GitHub raw URL). It verifies the SHA-256 from `checksums.txt`, and stops if that file or its entry is missing. It skips this check only when the machine has no hash tool. It installs to `INSTALL_DIR`, and runs `--version` before it reports success.
- Homebrew formula published to a tap by GoReleaser.
- Pre-built binaries on GitHub Releases (one per OS/arch).
- `cargo install --locked --git https://github.com/yarlson/lnk lnk` for a from-source install.

## GoReleaser

`.goreleaser.yml` drives release artifacts: Rust cross-platform binaries (Linux targets are static `*-unknown-linux-musl`) with GoReleaser-provided version, archives, checksums, and the Homebrew tap update. Snapshot releases are exercised in CI.

## GitHub Actions

Three workflows under `.github/workflows/`:

- **ci.yml** — runs on push to `main` and on PRs. Ubuntu runs fmt, clippy, `bash -n install.sh` and the release build; tests run on Ubuntu, macOS and Windows; a GoReleaser snapshot release follows. Tests that execute shell scripts are Unix-only.
- **release.yml** — runs on tag push (`v*`). Runs `cargo test` then `goreleaser release --clean` with `HOMEBREW_TAP_TOKEN` so the Homebrew tap repo can be updated.
- **validate.yml** — runs on PRs that touch release, Rust, installer, or workflow inputs. Runs `bash -n install.sh`, `goreleaser check` and a snapshot release to fail fast on release-config regressions.

## Linting

- `make lint` and CI run clippy with `-D warnings`.
- `make fmt` and CI enforce `cargo fmt --all -- --check`.

## Distribution shape

- One binary, no runtime files. Configuration is the user's repo path and (optionally) the `LNK_HOME`, `XDG_CONFIG_HOME`, and `NO_COLOR` environment variables.
- The binary shells out to system `git`. There is no embedded git library.
