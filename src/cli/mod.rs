use std::io::IsTerminal;

use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::config::{CliFlagValues, CliSettings};
use crate::error::LnkError;
use crate::output;

mod bootstrap;
mod doctor;
mod init;
mod mutate;
mod sync;

pub fn run() {
    let matches = command().get_matches();
    if let Err(err) = execute_matches(&matches) {
        let mut writer = output::Writer::new(
            std::io::stderr(),
            error_output_style(&matches),
            matches.get_flag("quiet"),
        );
        output::render_error(&mut writer, &err);
        std::process::exit(1);
    }
}

pub fn command() -> Command {
    Command::new(env!("CARGO_PKG_NAME"))
        .version(version())
        .about(output::SHORT_ABOUT)
        .long_about(output::LONG_ABOUT)
        .arg_required_else_help(false)
        .disable_help_subcommand(true)
        .arg(
            Arg::new("colors")
                .long("colors")
                .value_name("auto|always|never")
                .default_value("auto")
                .num_args(1)
                .global(true)
                .help("when to use colors"),
        )
        .arg(
            Arg::new("emoji")
                .long("emoji")
                .action(ArgAction::SetTrue)
                .global(true)
                .conflicts_with("no-emoji")
                .help("enable emoji in output"),
        )
        .arg(
            Arg::new("no-emoji")
                .long("no-emoji")
                .action(ArgAction::SetTrue)
                .global(true)
                .help("disable emoji in output"),
        )
        .arg(
            Arg::new("quiet")
                .long("quiet")
                .short('q')
                .action(ArgAction::SetTrue)
                .global(true)
                .help("suppress all output"),
        )
        .subcommand(init::command())
        .subcommand(mutate::add_command())
        .subcommand(mutate::rm_command())
        .subcommand(sync::list_command())
        .subcommand(sync::status_command())
        .subcommand(sync::diff_command())
        .subcommand(sync::push_command())
        .subcommand(sync::pull_command())
        .subcommand(doctor::command())
        .subcommand(bootstrap::command())
}

fn version() -> &'static str {
    option_env!("LNK_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

pub fn settings_from_matches(matches: &ArgMatches) -> crate::error::Result<CliSettings> {
    CliSettings::from_flags(CliFlagValues {
        colors: matches
            .get_one::<String>("colors")
            .map(String::as_str)
            .unwrap_or("auto"),
        no_emoji: matches.get_flag("no-emoji"),
        quiet: matches.get_flag("quiet"),
    })
}

pub fn execute_matches(matches: &ArgMatches) -> crate::error::Result<()> {
    let settings = settings_from_matches(matches)?;
    let style = settings.config.output_style(
        std::env::var_os("NO_COLOR").is_some(),
        std::io::stdout().is_terminal(),
    );

    match matches.subcommand() {
        Some(("init", sub_matches)) => init::execute(sub_matches, settings, style),
        Some(("add", sub_matches)) => mutate::execute_add(sub_matches, settings, style),
        Some(("rm", sub_matches)) => mutate::execute_rm(sub_matches, settings, style),
        Some(("bootstrap", _)) => bootstrap::execute(settings, style),
        Some(("list", sub_matches)) => sync::execute_list(sub_matches, settings, style),
        Some(("status", _)) => sync::execute_status(settings, style),
        Some(("diff", _)) => sync::execute_diff(settings, style),
        Some(("push", sub_matches)) => sync::execute_push(sub_matches, settings, style),
        Some(("pull", sub_matches)) => sync::execute_pull(sub_matches, settings, style),
        Some(("doctor", sub_matches)) => doctor::execute(sub_matches, settings, style),
        Some((name, _)) => Err(LnkError::not_implemented(name)),
        None => Ok(()),
    }
}

pub(super) fn output_result<W: std::io::Write>(
    writer: &output::Writer<W>,
) -> crate::error::Result<()> {
    if let Some(err) = writer.err() {
        return Err(LnkError::filesystem(format!(
            "failed to write output: {err}"
        )));
    }
    Ok(())
}

fn error_output_style(matches: &ArgMatches) -> output::OutputStyle {
    match settings_from_matches(matches) {
        Ok(settings) => settings.config.output_style(
            std::env::var_os("NO_COLOR").is_some(),
            std::io::stderr().is_terminal(),
        ),
        Err(_) => output::OutputStyle {
            colors: false,
            emoji: !matches.get_flag("no-emoji"),
        },
    }
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::{command, settings_from_matches, version};
    use crate::config::ColorMode;
    use crate::error::ErrorKind as LnkErrorKind;

    #[test]
    fn help_names_lnk() {
        let help = command().render_long_help().to_string();

        assert!(help.contains("lnk"));
        assert!(help.contains("Git-native dotfiles management"));
    }

    #[test]
    fn version_uses_build_version() {
        let err = command()
            .try_get_matches_from(["lnk", "--version"])
            .expect_err("--version should print and exit");

        assert_eq!(err.kind(), ErrorKind::DisplayVersion);
        assert!(err.to_string().contains(version()));
    }

    #[test]
    fn global_flags_parse_final_output_settings() {
        let matches = command()
            .try_get_matches_from(["lnk", "--colors", "always", "--no-emoji", "--quiet"])
            .unwrap();

        let settings = settings_from_matches(&matches).unwrap();

        assert_eq!(settings.config.color_mode(), ColorMode::Always);
        assert!(settings.quiet);
        assert!(!settings.config.output_style(false, false).emoji);
    }

    #[test]
    fn emoji_flag_keeps_default_enabled_emoji() {
        let matches = command().try_get_matches_from(["lnk", "--emoji"]).unwrap();

        let settings = settings_from_matches(&matches).unwrap();

        assert!(settings.config.output_style(false, false).emoji);
    }

    #[test]
    fn emoji_flags_are_mutually_exclusive() {
        let err = command()
            .try_get_matches_from(["lnk", "--emoji", "--no-emoji"])
            .unwrap_err();

        assert_eq!(err.kind(), ErrorKind::ArgumentConflict);
    }

    #[test]
    fn invalid_colors_returns_structured_error() {
        let matches = command()
            .try_get_matches_from(["lnk", "--colors", "invalid"])
            .unwrap();

        let err = settings_from_matches(&matches).unwrap_err();

        assert_eq!(err.kind(), &LnkErrorKind::InvalidColor);
        assert_eq!(err.suggestion(), Some("use auto, always, or never"));
    }

    #[test]
    fn doctor_command_parses_phase_seven_flags() {
        let matches = command()
            .try_get_matches_from(["lnk", "doctor", "--host", "work", "--dry-run"])
            .unwrap();
        let (_, sub_matches) = matches.subcommand().unwrap();

        assert_eq!(
            sub_matches.get_one::<String>("host").map(String::as_str),
            Some("work")
        );
        assert!(sub_matches.get_flag("dry-run"));
    }

    #[test]
    fn init_command_parses_phase_four_flags() {
        let matches = command()
            .try_get_matches_from(["lnk", "init", "-r", "repo", "--force", "--no-bootstrap"])
            .unwrap();
        let (_, sub_matches) = matches.subcommand().unwrap();

        assert_eq!(
            sub_matches.get_one::<String>("remote").map(String::as_str),
            Some("repo")
        );
        assert!(sub_matches.get_flag("force"));
        assert!(sub_matches.get_flag("no-bootstrap"));
    }
}
