# Doctor Flow

`lnk doctor` scans for three issue classes (invalid entries, broken symlinks and unsafe entries) and either reports them (`--dry-run`) or fixes them. Scope is determined by `--host` (default: common configuration).

## Issues detected

### Invalid entries

`DoctorService::preview` flags an index entry as invalid if either:

- The cleaned path begins with `..` or is absolute. This means the entry would escape the storage root — no legitimate add produces these.
- The corresponding stored file doesn't exist at `Tracker::host_storage_path()/relative_path`.

Only "not found" (or a parent that is a file) counts as missing. A permission or I/O error stops the command.

### Broken symlinks

`DoctorService::preview` flags an entry whose stored file _does_ exist but whose `~/<relative_path>` is not a valid symlink to it. Validity is checked with `FileSystem::symlink_status`, which resolves relative link targets against the link's directory and compares absolute paths. Entries with paths that escape storage are skipped here (already covered as invalid entries).

### Unsafe entries

An entry is unsafe, so that `fix` only reports it, if any of these is true:

- Its home path is the lnk repository, inside it, or a parent of it.
- A symlinked parent takes its home path out of the home directory, or a symlink stored in the repository is on the way to it.
- A symlink inside the repository is on the way to its stored file, or the stored file belongs to git, an index or host storage.

A user's own symlinked parent that stays inside the home directory (`~/.vim -> ~/cloud/vim`) is safe.

## Result shape

```rust
pub struct DoctorResult {
    pub invalid_entries: Vec<String>,
    pub broken_symlinks: Vec<String>,
    pub backed_up: Vec<String>,
    pub unsafe_entries: Vec<String>,
}
```

`has_issues()` and `total_issues()` are convenience helpers used by the CLI for messaging. `backed_up` tracks managed items whose pre-existing real files were renamed to `.lnk-backup` during symlink restoration.

## Preview (`lnk doctor --dry-run`)

`DoctorService::preview` runs all scans and returns the `DoctorResult` without mutating anything. An entry that is listed twice counts once. The CLI renders each issue class in its own section. It suggests a run without `--dry-run` only when that run can repair something.

## Fix (`lnk doctor`)

`DoctorService::fix`:

1. Run `preview` to compute the `DoctorResult`.
2. If there are no issues, return early.
3. If any broken symlinks were found, call `SyncService::restore_symlinks_for_items`. This is the same code path used by `lnk pull` and includes the `.lnk-backup` rename safety net for pre-existing real files, including refusal to overwrite an existing backup path.
4. If any invalid entries were found, rewrite the index without them, `git add` the index file, and, if that staged a change, commit with `lnk: cleaned N invalid entry|entries` (singular/plural picked by count). If git fails, the index file and the git index are restored.

The CLI then renders sections for fixed broken symlinks (including any backup notice for files renamed to `.lnk-backup`), removed invalid entries, and a summary of all fixes applied. It suggests `lnk push` to sync the cleanup commit to the remote.

If unsafe entries remain, the heading says that the repair was partial or not possible, and the command exits non-zero, also with `--quiet`.

## Notes on scope

- `doctor` operates on exactly one index file (common or one host) per invocation. Use multiple invocations to scan all hosts; there is no `--all`.
- A managed path that exists in both common and host scopes — possible but unusual — is checked independently in each scope.
- `fix` preserves the order in which `preview` was called; if a broken symlink restoration fails, invalid-entry pruning is not attempted in that run.
