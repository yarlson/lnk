//! Output fragments shared by several commands.

use std::io::Write;

use crate::{
    output,
    paths::{DisplayPath, HostScope, RepoPath, home_dir_opt},
};

pub(super) fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

/// ` (host: name)` for a host scope, nothing for common configuration.
pub(super) fn host_suffix(scope: &HostScope) -> String {
    scope
        .host()
        .map(|host| format!(" (host: {})", host.as_str()))
        .unwrap_or_default()
}

pub(super) fn repo_display(repo_path: &RepoPath) -> DisplayPath {
    DisplayPath::new(repo_path.as_path(), home_dir_opt().as_deref())
}

pub(super) fn items<W: Write>(
    writer: &mut output::Writer<W>,
    indent: &str,
    items: &[String],
    style: impl Fn(&str) -> output::Message,
) {
    for item in items {
        writer.write_str(indent).writeln(style(item));
    }
}

pub(super) fn backup_notice<W: Write>(writer: &mut output::Writer<W>, items: &[String]) {
    if items.is_empty() {
        return;
    }
    writer.write_str("\n   ").writeln(output::warning(format!(
        "Backed up {} existing {} to .lnk-backup:",
        items.len(),
        plural(items.len(), "file", "files")
    )));
    for item in items {
        writer
            .write_str("      ~/")
            .write_str(item)
            .write_str(" → ")
            .writeln(output::colored(
                format!("~/{item}.lnk-backup"),
                output::COLOR_YELLOW,
            ));
    }
}

/// Copies that a move between filesystems could not delete.
pub(super) fn leftover_notice<W: Write>(
    writer: &mut output::Writer<W>,
    leftovers: impl IntoIterator<Item = std::path::PathBuf>,
) {
    for path in leftovers {
        writer.write_str("   ").writeln(output::warning(format!(
            "Could not delete the old copy: {}",
            path.display()
        )));
    }
}
