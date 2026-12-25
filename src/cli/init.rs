use std::io::Write;

use clap::{Arg, ArgAction, ArgMatches, Command};

use super::render;
use crate::{
    config::CliSettings,
    error::{LnkError, Result},
    init::{InitOptions, InitOutcome, InitService},
    output,
    paths::RepoPath,
};

pub(super) fn command() -> Command {
    Command::new("init")
        .about("🎯 initialize a new lnk repository")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
        .arg(
            Arg::new("remote")
                .long("remote")
                .short('r')
                .value_name("url")
                .num_args(1)
                .help("clone from remote URL instead of creating empty repository"),
        )
        .arg(
            Arg::new("no-bootstrap")
                .long("no-bootstrap")
                .action(ArgAction::SetTrue)
                .help("skip automatic execution of bootstrap script after cloning"),
        )
        .arg(
            Arg::new("force")
                .long("force")
                .action(ArgAction::SetTrue)
                .help(
                    "with --remote, replace a non-empty lnk directory \
                     (WARNING: overwrites its existing content)",
                ),
        )
}

pub(super) fn execute(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let service = InitService::new(repo_path.clone());
    let remote = matches.get_one::<String>("remote").map(String::as_str);
    let no_bootstrap = matches.get_flag("no-bootstrap");
    let force = matches.get_flag("force");
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if force
        && remote.is_some_and(|url| !url.trim().is_empty())
        && service.has_existing_content()?
    {
        writer
            .writeln(output::warning(
                "Using --force flag: this will overwrite the existing lnk directory",
            ))
            .write_str("   ")
            .writeln(output::info("Only use this if you understand the risks"))
            .write_str("\n");
    }
    // A warning that cannot be shown must stop the destructive step.
    super::output_result(&writer)?;

    let outcome = service.init(InitOptions {
        remote_url: remote,
        force,
    })?;

    match (remote, outcome) {
        (
            Some(remote),
            InitOutcome::Remote {
                host_configs,
                leftover_backup,
            },
        ) => {
            write_remote_header(&mut writer, &repo_path, remote);
            render::leftover_notice(&mut writer, leftover_backup);
            if no_bootstrap {
                writer.writeln(output::info("Skipped bootstrap (--no-bootstrap)"));
            } else {
                super::bootstrap::run_after_clone(&repo_path, &mut writer)?;
            }
            write_remote_next_steps(&mut writer, &host_configs);
        }
        (_, InitOutcome::Local { adopted_existing }) => {
            write_local_init(&mut writer, &repo_path, adopted_existing);
        }
        (None, InitOutcome::Remote { .. }) => {
            return Err(LnkError::environment(
                "remote init outcome missing remote URL",
            ));
        }
    }

    super::output_result(&writer)
}

fn write_remote_header<W: Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    remote: &str,
) {
    writer
        .writeln(output::target("Initialized lnk repository"))
        .write_str("   ")
        .write(output::Message::new("Cloned from: ").emoji("📦"))
        .writeln(output::colored(remote, output::COLOR_CYAN));
    write_location(writer, repo_path);
}

fn write_location<W: Write>(writer: &mut output::Writer<W>, repo_path: &RepoPath) {
    writer
        .write_str("   ")
        .write(output::Message::new("Location: ").emoji("📁"))
        .writeln(output::colored(
            render::repo_display(repo_path).as_str(),
            output::COLOR_GRAY,
        ));
}

fn write_local_init<W: Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    adopted_existing: bool,
) {
    writer.writeln(output::target("Initialized empty lnk repository"));
    write_location(writer, repo_path);
    if adopted_existing {
        writer.writeln(output::info("Existing lnk repository adopted"));
    }
    writer
        .write_str("\n")
        .writeln(output::info("Next steps:"))
        .write_str("   • Run ")
        .write(output::bold("lnk add <file>"))
        .write_str(" to start managing dotfiles\n")
        .write_str("   • Add a remote with: ")
        .writeln(output::bold("git remote add origin <url>"));
}

fn write_remote_next_steps<W: Write>(writer: &mut output::Writer<W>, hosts: &[String]) {
    writer
        .write_str("\n")
        .writeln(output::info("Next steps:"))
        .write_str("   • Run ")
        .write(output::bold("lnk pull"))
        .write_str(" to restore symlinks\n");

    for host in hosts {
        writer
            .write_str("   • Run ")
            .write(output::bold(format!("lnk pull --host {host}")))
            .write_str(" to restore the ")
            .write_str(host)
            .write_str(" configuration\n");
    }

    writer
        .write_str("   • Use ")
        .write(output::bold("lnk add <file>"))
        .write_str(" to manage new files\n");
}
