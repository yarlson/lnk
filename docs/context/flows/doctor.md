# Doctor Flow

`lnk doctor` scans for two issue classes and either reports them (`--dry-run`) or fixes them. Scope is determined by `--host` (default: common configuration).

## Issues detected

### Invalid entries

`DoctorService::preview` flags an index entry as invalid if either:

- The cleaned path begins with `..` or is absolute. This means the entry would escape the storage root — no legitimate add produces these.
- The corresponding stored file doesn't exist at `Tracker::host_storage_path()/relative_path`.

Only "not found" (or a parent that is a file) counts as missing. A permission or I/O error stops the command.

### Broken symlinks

`DoctorService::preview` flags an entry whose stored file _does_ exist but whose `~/<relative_path>` is not a valid symlink to it. Validity is checked with `FileSystem::symlink_status`, which resolves relative link targets against the link's directory and compares absolute paths. Entries with paths that escape storage are skipped here (already covered as invalid entries).

### Unsafe entries

An entry whose home path is the lnk repository or a parent of it cannot be restored. It is reported, and `fix` leaves it alone.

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

`DoctorService::preview` runs both scans and returns the `DoctorResult` without mutating anything. The CLI renders broken symlinks and invalid entries in two separate sections and tells the user to re-run without `--dry-run` to apply.

## Fix (`lnk doctor`)

`DoctorService::fix`:

1. Run `preview` to compute the `DoctorResult`.
2. If there are no issues, return early.
3. If any broken symlinks were found, call `SyncService::restore_symlinks_for_items`. This is the same code path used by `lnk pull` and includes the `.lnk-backup` rename safety net for pre-existing real files, including refusal to overwrite an existing backup path.
4. If any invalid entries were found, rewrite the index without them, `git add` the index file, and, if that staged a change, commit with `lnk: cleaned N invalid entry|entries` (singular/plural picked by count).

The CLI then renders sections for fixed broken symlinks (including any backup notice for files renamed to `.lnk-backup`), removed invalid entries, and a summary of all fixes applied. It suggests `lnk push` to sync the cleanup commit to the remote.

## Notes on scope

- `doctor` operates on exactly one index file (common or one host) per invocation. Use multiple invocations to scan all hosts; there is no `--all`.
- A managed path that exists in both common and host scopes — possible but unusual — is checked independently in each scope.
- `fix` preserves the order in which `preview` was called; if a broken symlink restoration fails, invalid-entry pruning is not attempted in that run.
