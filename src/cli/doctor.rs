use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::{
    config::CliSettings,
    doctor::{DoctorResult, DoctorService},
    error::Result,
    output,
    paths::{HostName, HostScope, RepoPath},
};

pub(super) fn command() -> Command {
    Command::new("doctor")
        .about("find and fix repository health issues")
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
    let host = matches.get_one::<String>("host").map(String::as_str);
    let service = DoctorService::new(repo_path, host_scope_or_common(host)?);
    let result = if matches.get_flag("dry-run") {
        service.preview()?
    } else {
        service.fix()?
    };

    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    if matches.get_flag("dry-run") {
        write_preview(&mut writer, host, &result);
    } else {
        write_fix_result(&mut writer, host, &result);
    }
    super::output_result(&writer)
}

fn host_scope_or_common(host: Option<&str>) -> Result<HostScope> {
    match host {
        Some(host) if !host.is_empty() => Ok(HostScope::Host(HostName::new(host)?)),
        _ => Ok(HostScope::Common),
    }
}

fn write_preview<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    result: &DoctorResult,
) {
    write_heading(writer, host, "Doctor dry run");
    if !result.has_issues() {
        writer.write_str("   No issues found\n");
        return;
    }

    write_issue_sections(writer, result);
    writer.write_str("\n   Run lnk doctor without --dry-run to repair issues\n");
}

fn write_fix_result<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    result: &DoctorResult,
) {
    write_heading(writer, host, "Doctor repaired repository health");
    if !result.has_issues() {
        writer.write_str("   No issues found\n");
        return;
    }

    if !result.broken_symlinks.is_empty() {
        writer
            .write_str("   ")
            .writeln(output::Message::new(format!(
                "Repaired {} {}:",
                result.broken_symlinks.len(),
                symlink_noun(result.broken_symlinks.len())
            )));
        write_items(writer, &result.broken_symlinks);
        write_backup_notice(writer, &result.backed_up);
    }

    if !result.invalid_entries.is_empty() {
        if !result.broken_symlinks.is_empty() {
            writer.write_str("\n");
        }
        writer
            .write_str("   ")
            .writeln(output::Message::new(format!(
                "Removed {} invalid {}:",
                result.invalid_entries.len(),
                entry_noun(result.invalid_entries.len())
            )));
        write_items(writer, &result.invalid_entries);
    }

    writer.write_str("\n   Run lnk push to sync repairs\n");
}

fn write_heading<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    text: &str,
) {
    match host {
        Some(host) => writer.writeln(output::Message::new(format!("{text} (host: {host})"))),
        None => writer.writeln(output::Message::new(text)),
    };
}

fn write_issue_sections<W: std::io::Write>(writer: &mut output::Writer<W>, result: &DoctorResult) {
    if !result.broken_symlinks.is_empty() {
        writer
            .write_str("   ")
            .writeln(output::Message::new(format!(
                "Broken {}:",
                symlink_noun(result.broken_symlinks.len())
            )));
        write_items(writer, &result.broken_symlinks);
    }

    if !result.invalid_entries.is_empty() {
        if !result.broken_symlinks.is_empty() {
            writer.write_str("\n");
        }
        writer
            .write_str("   ")
            .writeln(output::Message::new(format!(
                "Invalid {}:",
                entry_noun(result.invalid_entries.len())
            )));
        write_items(writer, &result.invalid_entries);
    }
}

fn write_items<W: std::io::Write>(writer: &mut output::Writer<W>, items: &[String]) {
    for item in items {
        writer
            .write_str("      ")
            .writeln(output::Message::new(item));
    }
}

fn write_backup_notice<W: std::io::Write>(writer: &mut output::Writer<W>, items: &[String]) {
    if items.is_empty() {
        return;
    }
    writer
        .write_str("\n   ")
        .writeln(output::Message::new(format!(
            "Backed up {} existing {} to .lnk-backup:",
            items.len(),
            file_noun(items.len())
        )));
    for item in items {
        writer
            .write_str("      ~/")
            .write_str(item)
            .write_str(" -> ~/")
            .write_str(item)
            .write_str(".lnk-backup\n");
    }
}

fn symlink_noun(count: usize) -> &'static str {
    if count == 1 { "symlink" } else { "symlinks" }
}

fn entry_noun(count: usize) -> &'static str {
    if count == 1 { "entry" } else { "entries" }
}

fn file_noun(count: usize) -> &'static str {
    if count == 1 { "file" } else { "files" }
}
