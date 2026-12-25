# Bootstrap Flow

Bootstrap is an opt-in escape hatch for "things you want done after cloning that aren't dotfiles" — installing packages, setting up shells, configuring app preferences. It is a single optional `bootstrap.sh` at the repo root.

## Discovery

`BootstrapRunner::find_script`:

1. Confirms the repo is a Git repository (else `ErrorKind::NotInitialized`).
2. Returns `Some("bootstrap.sh")` if `<repo>/bootstrap.sh` is a regular file, else `None`. An unreadable path is an error.

The CLI uses `None` to mean "no bootstrap configured" rather than a hard failure.

## Execution

`BootstrapRunner::run_script(script_name, output)`:

1. Require the regular file — `ErrorKind::BootstrapNotFound` otherwise.
2. Run `bash bootstrap.sh` with `current_dir = repo_path`. lnk does not change the file mode, so the work tree stays clean.
3. On non-zero exit, `ErrorKind::BootstrapFailed` with the underlying error string as a suggestion.

The script always runs through `bash`, regardless of the file's shebang or executable bit.

## Trigger points

- `lnk init -r <url>` — runs automatically after a successful clone unless `--no-bootstrap`. A failure here is reported with a warning but does not roll back the clone; the user is told to retry with `lnk bootstrap`.
- `lnk bootstrap` — runs the script on demand. Prints a "no bootstrap script found" message with a sample template if the file is absent.

## I/O wiring

The script inherits stdin. It also inherits stdout and stderr, so prompts, colors and progress indicators work, unless `--quiet` is set: then both are discarded (`ScriptOutput::Discard`). Emoji and color settings do not filter the script's output.

## Boundaries

- lnk does not parse, lint, or sandbox the script. The user owns its content.
- lnk does not record execution state. Re-running `lnk bootstrap` re-runs the full script.
- A bootstrap script is repo-wide, not per-host. There is no `bootstrap.<host>.sh` convention.
