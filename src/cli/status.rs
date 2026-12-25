use std::io::Write;

use clap::Command;

use super::render;
use crate::{
    config::CliSettings,
    error::Result,
    git::StatusInfo,
    output,
    paths::{HostScope, RepoPath},
    sync::SyncService,
};

pub(super) fn command() -> Command {
    Command::new("status")
        .about("📊 show repository sync status")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn execute(settings: CliSettings, style: output::OutputStyle) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let status = SyncService::new(repo_path.clone(), HostScope::Common).status()?;
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if status.remote.is_empty() {
        write_no_remote_status(&mut writer, &repo_path, &status);
    } else if status.dirty {
        write_dirty_status(&mut writer, &repo_path, &status);
    } else if status.ahead == 0 && status.behind == 0 {
        writer
            .writeln(output::success("Repository is up to date"))
            .write_str("   ")
            .write(output::Message::new("Synced with ").emoji("📡"))
            .writeln(output::colored(&status.remote, output::COLOR_CYAN));
    } else {
        write_sync_status(&mut writer, &status);
    }

    super::output_result(&writer)
}

fn write_no_remote_status<W: Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    status: &StatusInfo,
) {
    if status.dirty {
        writer.writeln(output::warning("Repository has uncommitted changes"));
    } else {
        writer.writeln(output::success("Working tree is clean"));
    }
    writer.write_str("   ").writeln(
        output::Message::new("No remote configured")
            .emoji("📡")
            .color(output::COLOR_GRAY),
    );
    if status.ahead > 0 {
        writer.write_str("   ").writeln(
            output::Message::new(format!(
                "{} local {} (no remote to compare against)",
                status.ahead,
                commit_noun(status.ahead)
            ))
            .emoji("⬆️")
            .color(output::COLOR_BRIGHT_YELLOW)
            .bold(),
        );
    }

    writer
        .write_str("\n")
        .write(output::info("Add a remote to enable "))
        .write(output::bold("lnk push"))
        .write_str(" / ")
        .write(output::bold("lnk pull"))
        .write_str("\n   ")
        .write(output::bold("git remote add origin <url>"))
        .write_str(" in ")
        .writeln(output::colored(
            render::repo_display(repo_path).as_str(),
            output::COLOR_CYAN,
        ));
}

fn write_dirty_status<W: Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    status: &StatusInfo,
) {
    writer
        .writeln(output::warning("Repository has uncommitted changes"))
        .write_str("   ")
        .write(output::Message::new("Remote: ").emoji("📡"))
        .writeln(output::colored(&status.remote, output::COLOR_CYAN));

    if status.ahead > 0 || status.behind > 0 {
        writer.write_str("\n");
        write_ahead_behind(writer, status, " (excluding uncommitted changes)");
    }

    writer
        .write_str("\n")
        .write(output::info("Run "))
        .write(output::bold("git add && git commit"))
        .write_str(" in ")
        .write(output::colored(
            render::repo_display(repo_path).as_str(),
            output::COLOR_CYAN,
        ))
        .write_str(" or ")
        .write(output::bold("lnk push"))
        .write_str(" to commit changes\n");
}

fn write_sync_status<W: Write>(writer: &mut output::Writer<W>, status: &StatusInfo) {
    writer
        .writeln(output::bold("Repository Status").emoji("📊"))
        .write_str("   ")
        .write(output::Message::new("Remote: ").emoji("📡"))
        .writeln(output::colored(&status.remote, output::COLOR_CYAN))
        .write_str("\n");
    write_ahead_behind(writer, status, " - ready to push");
    if status.ahead > 0 && status.behind == 0 {
        writer
            .write_str("\n")
            .write(output::info("Run "))
            .write(output::bold("lnk push"))
            .write_str(" to sync your changes\n");
    } else if status.behind > 0 {
        writer
            .write_str("\n")
            .write(output::info("Run "))
            .write(output::bold("lnk pull"))
            .write_str(" to get latest changes\n");
    }
}

fn write_ahead_behind<W: Write>(
    writer: &mut output::Writer<W>,
    status: &StatusInfo,
    ahead_note: &str,
) {
    if status.ahead > 0 {
        writer
            .write_str("   ")
            .write(
                output::Message::new(format!(
                    "{} {} ahead",
                    status.ahead,
                    commit_noun(status.ahead)
                ))
                .emoji("⬆️")
                .color(output::COLOR_BRIGHT_YELLOW)
                .bold(),
            )
            .write_str(ahead_note)
            .write_str("\n");
    }
    if status.behind > 0 {
        writer
            .write_str("   ")
            .write(
                output::Message::new(format!(
                    "{} {} behind",
                    status.behind,
                    commit_noun(status.behind)
                ))
                .emoji("⬇️")
                .color(output::COLOR_BRIGHT_RED)
                .bold(),
            )
            .write_str(" - run ")
            .write(output::bold("lnk pull"))
            .write_str("\n");
    }
}

fn commit_noun(count: usize) -> &'static str {
    render::plural(count, "commit", "commits")
}
