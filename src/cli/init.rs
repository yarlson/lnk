use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::{
    config::CliSettings,
    error::LnkError,
    init::{InitOptions, InitOutcome, InitService},
    output,
    paths::RepoPath,
};

pub(super) fn command() -> Command {
    Command::new("init")
        .about("initialize a new lnk repository")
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
                .help("force initialization even if managed files already exist"),
        )
}

pub(super) fn execute(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let repo_path = RepoPath::from_env();
    let service = InitService::new(repo_path.clone());
    let remote = matches.get_one::<String>("remote").map(String::as_str);
    let no_bootstrap = matches.get_flag("no-bootstrap");
    let force = matches.get_flag("force");
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if force && remote.is_some() && service.has_user_content() {
        writer
            .writeln(output::info(
                "Using --force flag: this will overwrite existing managed files",
            ))
            .write_str("\n");
    }

    let outcome = service.init(InitOptions {
        remote_url: remote,
        force,
    })?;

    match (remote, outcome) {
        (Some(remote), InitOutcome::Remote { host_configs }) => {
            write_remote_init(&mut writer, &repo_path, remote, no_bootstrap, &host_configs)?;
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

fn write_remote_init<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    remote: &str,
    no_bootstrap: bool,
    host_configs: &[String],
) -> crate::error::Result<()> {
    writer
        .writeln(output::Message::new("Initialized lnk repository"))
        .write_str("   Cloned from: ")
        .writeln(output::colored(remote, output::COLOR_CYAN))
        .write_str("   Location: ")
        .writeln(output::Message::new(repo_path.to_string()));

    if no_bootstrap {
        writer.writeln(output::info("Skipped bootstrap (--no-bootstrap)"));
    } else {
        super::bootstrap::run_after_clone(repo_path, writer)?;
    }

    write_remote_next_steps(writer, host_configs);
    Ok(())
}

fn write_local_init<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: &RepoPath,
    adopted_existing: bool,
) {
    writer
        .writeln(output::Message::new("Initialized empty lnk repository"))
        .write_str("   Location: ")
        .writeln(output::Message::new(repo_path.to_string()));
    if adopted_existing {
        writer.writeln(output::info("Existing lnk repository adopted"));
    }
    writer
        .writeln(output::info("Next steps:"))
        .write_str("   - Run lnk add <file> to start managing dotfiles\n")
        .write_str("   - Add a remote with: git remote add origin <url>\n");
}

fn write_remote_next_steps<W: std::io::Write>(writer: &mut output::Writer<W>, hosts: &[String]) {
    writer
        .write_str("\n")
        .writeln(output::info("Next steps:"))
        .write_str("   - Run lnk pull to restore symlinks\n");

    for host in hosts {
        writer
            .write_str("   - Run lnk pull --host ")
            .write_str(host)
            .write_str(" to restore the ")
            .write_str(host)
            .write_str(" configuration\n");
    }

    writer.write_str("   - Use lnk add <file> to manage new files\n");
}
