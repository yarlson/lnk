use std::io::Write;

use clap::{Arg, ArgAction, ArgMatches, Command};

use super::render;
use crate::{
    config::CliSettings,
    error::{LnkError, Result},
    output,
    paths::{HostName, HostScope, RepoPath},
    sync::SyncService,
    tracker::host_configs,
};

pub(super) fn command() -> Command {
    Command::new("list")
        .about("📋 list files managed by lnk")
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

pub(super) fn execute(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if matches.get_flag("all") {
        write_all_lists(&mut writer, repo_path)?;
    } else {
        let scope = super::host_scope(matches)?;
        let items = SyncService::new(repo_path, scope.clone()).list()?;
        write_single_list(&mut writer, &scope, &items);
    }
    super::output_result(&writer)
}

fn write_single_list<W: Write>(
    writer: &mut output::Writer<W>,
    scope: &HostScope,
    items: &[String],
) {
    let (label, add_command) = match scope.host() {
        Some(host) => (
            format!("host: {}", host.as_str()),
            format!("lnk add --host {} <file>", host.as_str()),
        ),
        None => ("common".to_owned(), "lnk add <file>".to_owned()),
    };

    if items.is_empty() {
        writer
            .writeln(
                output::bold(format!("No files currently managed by lnk ({label})")).emoji("📋"),
            )
            .write_str("   ")
            .write(output::info("Use "))
            .write(output::bold(add_command))
            .write_str(" to start managing files\n");
        return;
    }

    writer
        .writeln(
            output::bold(format!(
                "Files managed by lnk ({label}) ({} {}):",
                items.len(),
                render::plural(items.len(), "item", "items")
            ))
            .emoji("📋"),
        )
        .write_str("\n");
    render::items(writer, "   ", items, |item| output::link(item));
    writer
        .write_str("\n")
        .write(output::info("Use "))
        .write(output::bold("lnk status"))
        .write_str(" to check sync status\n");
}

fn write_all_lists<W: Write>(writer: &mut output::Writer<W>, repo_path: RepoPath) -> Result<()> {
    let common = SyncService::new(repo_path.clone(), HostScope::Common);
    common.ensure_initialized()?;
    let hosts = host_configs(repo_path.as_path())?;

    writer
        .writeln(output::bold("All configurations managed by lnk").emoji("📋"))
        .write_str("\n");
    write_section(writer, "Common configuration", "🌐", &common.list());

    for host in hosts {
        // One unreadable index must not hide the other hosts.
        let items = HostName::new(host.as_str()).and_then(|name| {
            if name.as_str() != host {
                return Err(LnkError::environment(
                    "hostname must not start or end with a space",
                ));
            }
            SyncService::new(repo_path.clone(), HostScope::Host(name)).list()
        });
        writer.write_str("\n");
        write_section(writer, &format!("Host: {host}"), "🖥️", &items);
        if items.is_ok() {
            writer
                .write_str("   ")
                .write(output::info("Run "))
                .write(output::bold(format!("lnk pull --host {host}")))
                .write_str(" to restore these symlinks\n");
        }
    }

    writer
        .write_str("\n")
        .write(output::info("Use "))
        .write(output::bold("lnk list --host <hostname>"))
        .write_str(" to see a single host configuration\n");
    Ok(())
}

fn write_section<W: Write>(
    writer: &mut output::Writer<W>,
    title: &str,
    emoji: &'static str,
    items: &Result<Vec<String>>,
) {
    match items {
        Ok(items) => {
            writer.writeln(
                output::bold(format!(
                    "{title} ({} {}):",
                    items.len(),
                    render::plural(items.len(), "item", "items")
                ))
                .emoji(emoji),
            );
            if items.is_empty() {
                writer
                    .write_str("   ")
                    .writeln(output::colored("(no files)", output::COLOR_GRAY));
            } else {
                render::items(writer, "   ", items, |item| output::link(item));
            }
        }
        Err(err) => {
            writer
                .write(output::bold(title).emoji(emoji))
                .write_str(" ")
                .writeln(output::colored(
                    format!("(error: {err})"),
                    output::COLOR_RED,
                ));
        }
    }
}
