use std::io::Write;

use clap::{Arg, ArgAction, ArgMatches, Command};

use super::render;
use crate::{
    config::CliSettings,
    doctor::{DoctorResult, DoctorService},
    error::{LnkError, Result},
    output,
    paths::{HostScope, RepoPath},
};

pub(super) fn command() -> Command {
    Command::new("doctor")
        .about("🩺 find and fix repository health issues")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
        .arg(
            Arg::new("host")
                .long("host")
                .short('H')
                .value_name("hostname")
                .num_args(1)
                .help("check specific host configuration"),
        )
        .arg(
            Arg::new("dry-run")
                .long("dry-run")
                .short('n')
                .action(ArgAction::SetTrue)
                .help("show issues without making changes"),
        )
}

pub(super) fn execute(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let scope = super::host_scope(matches)?;
    let service = DoctorService::new(repo_path, scope.clone());
    let dry_run = matches.get_flag("dry-run");
    let result = if dry_run {
        service.preview()?
    } else {
        service.fix()?
    };

    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    if dry_run {
        write_preview(&mut writer, &scope, &result);
    } else {
        write_fix_result(&mut writer, &scope, &result);
    }
    super::output_result(&writer)?;

    if !dry_run && !result.unsafe_entries.is_empty() {
        return Err(
            LnkError::filesystem("some entries could not be repaired safely").with_suggestion(
                "each entry must stay clear of the lnk repository's own files, and no symlink \
                 on its path may lead out of the repository or your home directory",
            ),
        );
    }
    Ok(())
}

fn write_preview<W: Write>(
    writer: &mut output::Writer<W>,
    scope: &HostScope,
    result: &DoctorResult,
) {
    write_heading(writer, scope, "Doctor dry run", "🔍");
    if !result.has_issues() {
        write_healthy(writer);
        return;
    }

    if !result.broken_symlinks.is_empty() {
        let title = format!(
            "Broken {}:",
            render::plural(result.broken_symlinks.len(), "symlink", "symlinks")
        );
        write_section(writer, &title, "🔗", &result.broken_symlinks);
    }
    if !result.invalid_entries.is_empty() {
        let title = format!(
            "Invalid {}:",
            render::plural(result.invalid_entries.len(), "entry", "entries")
        );
        write_section(writer, &title, "🗑️", &result.invalid_entries);
    }
    write_unsafe_entries(writer, result);
    if !result.broken_symlinks.is_empty() || !result.invalid_entries.is_empty() {
        writer.write_str("\n").writeln(output::info(
            "Run lnk doctor without --dry-run to repair issues",
        ));
    }
}

fn write_fix_result<W: Write>(
    writer: &mut output::Writer<W>,
    scope: &HostScope,
    result: &DoctorResult,
) {
    let repaired = result.broken_symlinks.len() + result.invalid_entries.len();
    let heading = if result.has_issues() && repaired == 0 {
        "Doctor could not repair the repository"
    } else if !result.unsafe_entries.is_empty() {
        "Doctor partially repaired repository health"
    } else {
        "Doctor repaired repository health"
    };
    write_heading(writer, scope, heading, "🩺");
    if !result.has_issues() {
        write_healthy(writer);
        return;
    }

    if !result.broken_symlinks.is_empty() {
        let count = result.broken_symlinks.len();
        let title = format!(
            "Repaired {count} {}:",
            render::plural(count, "symlink", "symlinks")
        );
        write_section(writer, &title, "🔗", &result.broken_symlinks);
        render::backup_notice(writer, &result.backed_up);
    }
    if !result.invalid_entries.is_empty() {
        let count = result.invalid_entries.len();
        let title = format!(
            "Removed {count} invalid {}:",
            render::plural(count, "entry", "entries")
        );
        write_section(writer, &title, "🗑️", &result.invalid_entries);
    }
    write_unsafe_entries(writer, result);

    if repaired > 0 {
        writer
            .write_str("\n")
            .write(output::info("Run "))
            .write(output::bold("lnk push"))
            .write_str(" to sync repairs\n");
    }
}

fn write_healthy<W: Write>(writer: &mut output::Writer<W>) {
    writer
        .write_str("   ")
        .writeln(output::success("Repository is healthy"))
        .write_str("   ")
        .writeln(output::Message::new("No issues found").emoji("📋"));
}

fn write_unsafe_entries<W: Write>(writer: &mut output::Writer<W>, result: &DoctorResult) {
    if !result.unsafe_entries.is_empty() {
        write_section(
            writer,
            "Refused to repair entries with unsafe paths:",
            "⚠️",
            &result.unsafe_entries,
        );
    }
}

fn write_heading<W: Write>(
    writer: &mut output::Writer<W>,
    scope: &HostScope,
    text: &str,
    emoji: &'static str,
) {
    writer.writeln(output::bold(format!("{text}{}", render::host_suffix(scope))).emoji(emoji));
}

fn write_section<W: Write>(
    writer: &mut output::Writer<W>,
    title: &str,
    emoji: &'static str,
    items: &[String],
) {
    writer
        .write_str("\n   ")
        .writeln(output::bold(title).emoji(emoji));
    render::items(writer, "      ", items, |item| output::Message::new(item));
}
