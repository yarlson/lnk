//! `diff`, `push` and `pull`.

use std::io::Write;

use clap::{Arg, ArgMatches, Command};

use super::render;
use crate::{
    config::CliSettings,
    error::{LnkError, Result},
    git::DiffColor,
    output,
    paths::{HostScope, RepoPath},
    sync::{RestoreInfo, SyncService},
};

const DEFAULT_PUSH_MESSAGE: &str = "lnk: sync configuration files";

pub(super) fn diff_command() -> Command {
    Command::new("diff")
        .about("📝 show uncommitted changes in the repository")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn push_command() -> Command {
    Command::new("push")
        .about("🚀 push local changes to remote repository")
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
        .about("⬇️ pull changes from remote and restore symlinks")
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

pub(super) fn execute_diff(settings: CliSettings, style: output::OutputStyle) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let sync = SyncService::new(repo_path, HostScope::Common);
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if writer.quiet() {
        if sync.has_diff()? {
            return Err(LnkError::git("repository has uncommitted changes"));
        }
        return Ok(());
    }

    let color = if writer.colors() {
        DiffColor::Always
    } else {
        DiffColor::Never
    };
    let diff = sync.diff(color)?;
    if diff.is_empty() {
        writer
            .writeln(output::success("No uncommitted changes"))
            .write_str("   ")
            .writeln(output::Message::new("Your dotfiles are clean").emoji("📁"));
    } else {
        writer.write_bytes(&diff).flush();
    }

    super::output_result(&writer)
}

pub(super) fn execute_push(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let message = matches
        .get_one::<String>("message")
        .map(String::as_str)
        .unwrap_or(DEFAULT_PUSH_MESSAGE);
    let repo_path = RepoPath::from_env();
    let info = SyncService::new(repo_path, HostScope::Common).push(message)?;

    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    writer.writeln(output::rocket("Successfully pushed changes"));
    if info.committed {
        writer
            .write_str("   ")
            .write(output::Message::new("Commit: ").emoji("💾"))
            .writeln(output::colored(message, output::COLOR_GRAY));
    }
    writer
        .write_str("   ")
        .writeln(output::Message::new("Synced to remote").emoji("📡"))
        .write_str("   ")
        .writeln(output::sparkles("Your dotfiles are up to date!"));
    super::output_result(&writer)
}

pub(super) fn execute_pull(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let scope = super::host_scope(matches)?;
    let info = SyncService::new(repo_path, scope.clone()).pull()?;
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    write_pull_result(&mut writer, &scope, &info);
    super::output_result(&writer)
}

fn write_pull_result<W: Write>(
    writer: &mut output::Writer<W>,
    scope: &HostScope,
    info: &RestoreInfo,
) {
    writer.writeln(
        output::Message::new(format!(
            "Successfully pulled changes{}",
            render::host_suffix(scope)
        ))
        .emoji("⬇️")
        .color(output::COLOR_BRIGHT_GREEN)
        .bold(),
    );
    write_problems(writer, info);

    if info.restored.is_empty() {
        if info.missing.is_empty() && info.refused.is_empty() {
            writer
                .write_str("   ")
                .writeln(output::success("All symlinks already in place"))
                .write_str("   ")
                .writeln(output::Message::new("Everything is up to date!").emoji("🎉"));
        }
        return;
    }

    writer.write_str("   ").writeln(output::link(format!(
        "Restored {} {}:",
        info.restored.len(),
        render::plural(info.restored.len(), "symlink", "symlinks")
    )));
    render::items(writer, "      ", &info.restored, |item| {
        output::sparkles(item)
    });
    render::backup_notice(writer, &info.backed_up);
    writer
        .write_str("\n   ")
        .writeln(output::Message::new("Your dotfiles are synced and ready!").emoji("🎉"));
}

fn write_problems<W: Write>(writer: &mut output::Writer<W>, info: &RestoreInfo) {
    if !info.missing.is_empty() {
        writer.write_str("   ").writeln(output::warning(format!(
            "{} tracked {} missing from the repository:",
            info.missing.len(),
            render::plural(info.missing.len(), "item is", "items are")
        )));
        render::items(writer, "      ", &info.missing, |item| {
            output::Message::new(item)
        });
        writer
            .write_str("   ")
            .write(output::info("Run "))
            .write(output::bold("lnk doctor"))
            .write_str(" to clean up stale entries\n");
    }
    if !info.refused.is_empty() {
        writer.write_str("   ").writeln(output::warning(
            "Refused to restore entries that overlap the lnk repository:",
        ));
        render::items(writer, "      ", &info.refused, |item| {
            output::Message::new(item)
        });
    }
}
