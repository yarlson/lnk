use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::{
    config::CliSettings,
    error::LnkError,
    git::StatusInfo,
    init::host_configs,
    output,
    paths::{DisplayPath, HostName, HostScope, RepoPath},
    sync::{RestoreInfo, SyncService},
};

const DEFAULT_PUSH_MESSAGE: &str = "lnk: sync configuration files";

pub(super) fn list_command() -> Command {
    Command::new("list")
        .about("list files managed by lnk")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
        .arg(
            Arg::new("host")
                .long("host")
                .short('H')
                .value_name("hostname")
                .num_args(1)
                .conflicts_with("all")
                .help("list files for specific host"),
        )
        .arg(
            Arg::new("all")
                .long("all")
                .short('a')
                .action(ArgAction::SetTrue)
                .help("list files for all hosts and common configuration"),
        )
}

pub(super) fn status_command() -> Command {
    Command::new("status")
        .about("show repository sync status")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn diff_command() -> Command {
    Command::new("diff")
        .about("show uncommitted changes in the repository")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn push_command() -> Command {
    Command::new("push")
        .about("push local changes to remote repository")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
        .arg(
            Arg::new("message")
                .value_name("message")
                .num_args(0..=1)
                .help("commit message for auto-committed changes"),
        )
}

pub(super) fn pull_command() -> Command {
    Command::new("pull")
        .about("pull changes from remote and restore symlinks")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
        .arg(
            Arg::new("host")
                .long("host")
                .short('H')
                .value_name("hostname")
                .num_args(1)
                .help("pull and restore symlinks for specific host"),
        )
}

pub(super) fn execute_list(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let repo_path = RepoPath::from_env();
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if let Some(host) = matches.get_one::<String>("host") {
        let host_scope = host_scope(host)?;
        let items = SyncService::new(repo_path, host_scope).list()?;
        write_single_list(&mut writer, Some(host), &items);
        return super::output_result(&writer);
    }

    if matches.get_flag("all") {
        write_all_lists(&mut writer, repo_path)?;
        return super::output_result(&writer);
    }

    let items = SyncService::new(repo_path, HostScope::Common).list()?;
    write_single_list(&mut writer, None, &items);
    super::output_result(&writer)
}

pub(super) fn execute_status(
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let repo_path = RepoPath::from_env();
    let status = SyncService::new(repo_path.clone(), HostScope::Common).status()?;
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if status.remote.is_empty() {
        write_no_remote_status(&mut writer, &repo_path, &status);
    } else if status.dirty {
        write_dirty_status(&mut writer, &repo_path, &status);
    } else if status.ahead == 0 && status.behind == 0 {
        writer
            .writeln(output::Message::new("Repository is up to date"))
            .write_str("   Synced with ")
            .writeln(output::colored(&status.remote, output::COLOR_CYAN));
    } else {
        write_sync_status(&mut writer, &status);
    }

    super::output_result(&writer)
}

pub(super) fn execute_diff(
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let repo_path = RepoPath::from_env();
    let sync = SyncService::new(repo_path, HostScope::Common);
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if writer.quiet() {
        if sync.has_diff()? {
            return Err(LnkError::git("repository has uncommitted changes"));
        }
        return Ok(());
    }

    let diff = sync.diff(writer.colors())?;
    if diff.is_empty() {
        writer
            .writeln(output::Message::new("No uncommitted changes"))
            .write_str("   Your dotfiles are clean\n");
    } else {
        writer.write_str(&diff);
    }

    super::output_result(&writer)
}

pub(super) fn execute_push(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let message = matches
        .get_one::<String>("message")
        .map(String::as_str)
        .unwrap_or(DEFAULT_PUSH_MESSAGE);
    let repo_path = RepoPath::from_env();
    SyncService::new(repo_path, HostScope::Common).push(message)?;

    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    writer
        .writeln(output::Message::new("Successfully pushed changes"))
        .write_str("   Commit: ")
        .writeln(output::Message::new(message))
        .write_str("   Synced to remote\n")
        .write_str("   Your dotfiles are up to date!\n");
    super::output_result(&writer)
}

pub(super) fn execute_pull(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let repo_path = RepoPath::from_env();
    let host = matches.get_one::<String>("host").map(String::as_str);
    let info = SyncService::new(repo_path, host_scope_or_common(host)?).pull()?;
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    write_pull_result(&mut writer, host, &info);
    super::output_result(&writer)
}

fn host_scope_or_common(host: Option<&str>) -> crate::error::Result<HostScope> {
    match host {
        Some(host) if !host.is_empty() => host_scope(host),
        _ => Ok(HostScope::Common),
    }
}

fn host_scope(host: &str) -> crate::error::Result<HostScope> {
    Ok(HostScope::Host(HostName::new(host)?))
}

fn write_single_list<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    items: &[String],
) {
    let label = match host {
        Some(host) => format!("host: {host}"),
        None => "common".to_owned(),
    };

    if items.is_empty() {
        writer
            .writeln(output::Message::new(format!(
                "No files currently managed by lnk ({label})"
            )))
            .write_str("   Use lnk add <file> to start managing files\n");
        return;
    }

    writer
        .writeln(output::Message::new(format!(
            "Files managed by lnk ({label}) ({} {}):",
            items.len(),
            item_noun(items.len())
        )))
        .write_str("\n");
    write_items(writer, items);
    writer
        .write_str("\n")
        .write_str("   Use lnk status to check sync status\n");
}

fn write_all_lists<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: RepoPath,
) -> crate::error::Result<()> {
    writer
        .writeln(output::Message::new("All configurations managed by lnk"))
        .write_str("\n");

    let common = SyncService::new(repo_path.clone(), HostScope::Common).list()?;
    writer.writeln(output::Message::new(format!(
        "Common configuration ({} {}):",
        common.len(),
        item_noun(common.len())
    )));
    write_optional_items(writer, &common);

    for host in host_configs(repo_path.as_path())? {
        let items = SyncService::new(repo_path.clone(), host_scope(&host)?).list()?;
        writer.write_str("\n").writeln(output::Message::new(format!(
            "Host: {host} ({} {}):",
            items.len(),
            item_noun(items.len())
        )));
        write_optional_items(writer, &items);
        writer
            .write_str("   Run lnk pull --host ")
            .write_str(&host)
            .write_str(" to restore these symlinks\n");
    }

    writer
        .write_str("\n")
        .write_str("   Use lnk list --host <hostname> to see a single host configuration\n");
    Ok(())
}

fn write_optional_items<W: std::io::Write>(writer: &mut output::Writer<W>, items: &[String]) {
    if items.is_empty() {
        writer.write_str("   (no files)\n");
    } else {
        write_items(writer, items);
    }
}

fn write_items<W: std::io::Write>(writer: &mut output::Writer<W>, items: &[String]) {
    for item in items {
        writer.write_str("   ").writeln(output::Message::new(item));
    }
}

fn write_no_remote_status<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    status: &StatusInfo,
) {
    if status.dirty {
        writer.writeln(output::Message::new("Repository has uncommitted changes"));
    } else {
        writer.writeln(output::Message::new("Working tree is clean"));
    }
    writer.write_str("   No remote configured\n");
    if status.ahead > 0 {
        writer
            .write_str("   ")
            .writeln(output::Message::new(format!(
                "{} local {} (no remote to compare against)",
                status.ahead,
                commit_noun(status.ahead)
            )));
    }

    let repo_display = repo_display_path(repo_path);
    writer
        .write_str("\n")
        .write_str("   Add a remote to enable lnk push / lnk pull\n")
        .write_str("   git remote add origin <url> in ")
        .writeln(output::colored(repo_display.as_str(), output::COLOR_CYAN));
}

fn write_dirty_status<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    status: &StatusInfo,
) {
    writer
        .writeln(output::Message::new("Repository has uncommitted changes"))
        .write_str("   Remote: ")
        .writeln(output::colored(&status.remote, output::COLOR_CYAN));

    if status.ahead > 0 || status.behind > 0 {
        writer.write_str("\n");
        write_ahead_behind(writer, status, true);
    }

    let repo_display = repo_display_path(repo_path);
    writer
        .write_str("\n")
        .write_str("   Run git add && git commit in ")
        .write(output::colored(repo_display.as_str(), output::COLOR_CYAN))
        .write_str(" or lnk push to commit changes\n");
}

fn write_sync_status<W: std::io::Write>(writer: &mut output::Writer<W>, status: &StatusInfo) {
    writer
        .writeln(output::Message::new("Repository Status"))
        .write_str("   Remote: ")
        .writeln(output::colored(&status.remote, output::COLOR_CYAN))
        .write_str("\n");
    write_ahead_behind(writer, status, false);
    if status.ahead > 0 && status.behind == 0 {
        writer.write_str("\n   Run lnk push to sync your changes\n");
    } else if status.behind > 0 {
        writer.write_str("\n   Run lnk pull to get latest changes\n");
    }
}

fn write_ahead_behind<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    status: &StatusInfo,
    dirty: bool,
) {
    if status.ahead > 0 {
        writer.write_str("   ").write_str(&format!(
            "{} {} ahead{}",
            status.ahead,
            commit_noun(status.ahead),
            if dirty {
                " (excluding uncommitted changes)"
            } else {
                " - ready to push"
            }
        ));
        writer.write_str("\n");
    }
    if status.behind > 0 {
        writer.write_str("   ").write_str(&format!(
            "{} {} behind - run lnk pull\n",
            status.behind,
            commit_noun(status.behind)
        ));
    }
}

fn write_pull_result<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    info: &RestoreInfo,
) {
    match host {
        Some(host) => writer.writeln(output::Message::new(format!(
            "Successfully pulled changes (host: {host})"
        ))),
        None => writer.writeln(output::Message::new("Successfully pulled changes")),
    };

    if info.restored.is_empty() {
        writer
            .write_str("   All symlinks already in place\n")
            .write_str("   Everything is up to date!\n");
        return;
    }

    writer
        .write_str("   ")
        .writeln(output::Message::new(format!(
            "Restored {} {}:",
            info.restored.len(),
            symlink_noun(info.restored.len())
        )));
    for item in &info.restored {
        writer
            .write_str("      ")
            .writeln(output::Message::new(item));
    }
    write_backup_notice(writer, &info.backed_up);
    writer.write_str("\n   Your dotfiles are synced and ready!\n");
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

fn item_noun(count: usize) -> &'static str {
    if count == 1 { "item" } else { "items" }
}

fn commit_noun(count: usize) -> &'static str {
    if count == 1 { "commit" } else { "commits" }
}

fn symlink_noun(count: usize) -> &'static str {
    if count == 1 { "symlink" } else { "symlinks" }
}

fn file_noun(count: usize) -> &'static str {
    if count == 1 { "file" } else { "files" }
}

fn repo_display_path(repo_path: &RepoPath) -> DisplayPath {
    DisplayPath::new(
        repo_path.as_path(),
        std::env::var_os("HOME")
            .as_deref()
            .map(std::path::Path::new),
    )
}
