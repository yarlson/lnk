use std::{
    ffi::{OsStr, OsString},
    io::IsTerminal,
};

use clap::{Arg, ArgAction, ArgMatches, Command, error::ErrorKind, value_parser};

use crate::config::{CliFlagValues, CliSettings, EmojiMode};
use crate::error::LnkError;
use crate::output;
use crate::paths::{HostName, HostScope};

mod bootstrap;
mod cd;
mod completion;
mod doctor;
mod init;
mod list;
mod mutate;
mod render;
mod status;
mod sync;

/// Short flags without a value. The rest of a cluster after any other flag is its value.
const BOOLEAN_SHORT_FLAGS: &str = "qnrfavh";

pub fn run() {
    let args = std::env::args_os().collect::<Vec<_>>();
    let matches = match parse(&args) {
        Ok(matches) => matches,
        Err(err) => exit_with_parse_error(err, &args),
    };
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

fn parse(args: &[OsString]) -> Result<ArgMatches, clap::Error> {
    let matches = command().try_get_matches_from(args)?;
    // clap checks conflicts per command level, before global values are merged.
    if matches.get_one::<bool>("emoji").is_some() && matches.get_flag("no-emoji") {
        return Err(command().error(
            ErrorKind::ArgumentConflict,
            "the argument '--emoji' cannot be used with '--no-emoji'",
        ));
    }
    Ok(matches)
}

fn exit_with_parse_error(err: clap::Error, args: &[OsString]) -> ! {
    // A bare `lnk` asks for help; it is not a mistake.
    if err.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand && args.len() <= 1 {
        if command().print_long_help().is_err() {
            std::process::exit(1);
        }
        std::process::exit(0);
    }
    if err.use_stderr() && quiet_requested(args.get(1..).unwrap_or_default()) {
        std::process::exit(err.exit_code());
    }
    err.exit()
}

/// Reads `--quiet` from arguments that clap could not parse.
fn quiet_requested(args: &[OsString]) -> bool {
    let args = args
        .iter()
        .map_while(|arg| (arg != "--").then(|| arg.to_str().unwrap_or_default()))
        .collect::<Vec<_>>();
    // `-r` means `--recursive` for `add`, but takes the URL for `init`.
    let r_takes_value = subcommand_name(&args) == Some("init");
    args.iter().any(|arg| {
        *arg == "--quiet"
            || arg.strip_prefix('-').is_some_and(|cluster| {
                cluster
                    .chars()
                    .take_while(|flag| {
                        BOOLEAN_SHORT_FLAGS.contains(*flag) && !(*flag == 'r' && r_takes_value)
                    })
                    .any(|flag| flag == 'q')
            })
    })
}

/// The first argument that is neither a flag nor the value of `--colors`.
fn subcommand_name<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if *arg == "--colors" {
            args.next();
        } else if !arg.starts_with('-') {
            return Some(arg);
        }
    }
    None
}

pub fn command() -> Command {
    Command::new(env!("CARGO_PKG_NAME"))
        .version(version())
        .about(output::SHORT_ABOUT)
        .long_about(output::LONG_ABOUT)
        .after_help(output::EXAMPLES)
        .arg_required_else_help(true)
        .disable_help_subcommand(false)
        .disable_version_flag(true)
        .arg(
            Arg::new("version")
                .long("version")
                .short('v')
                .action(ArgAction::Version)
                .help("print version"),
        )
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
                .value_name("bool")
                .value_parser(value_parser!(bool))
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("true")
                .hide_possible_values(true)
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
        .subcommand(list::command())
        .subcommand(status::command())
        .subcommand(sync::diff_command())
        .subcommand(sync::push_command())
        .subcommand(sync::pull_command())
        .subcommand(doctor::command())
        .subcommand(bootstrap::command())
        .subcommand(cd::command())
        .subcommand(completion::command())
}

fn version() -> &'static str {
    match option_env!("LNK_VERSION") {
        Some(version) if !version.is_empty() => version,
        _ => env!("CARGO_PKG_VERSION"),
    }
}

pub fn settings_from_matches(matches: &ArgMatches) -> crate::error::Result<CliSettings> {
    CliSettings::from_flags(CliFlagValues {
        colors: matches
            .get_one::<String>("colors")
            .map(String::as_str)
            .unwrap_or("auto"),
        emoji: emoji_mode(matches),
        quiet: matches.get_flag("quiet"),
    })
}

fn emoji_mode(matches: &ArgMatches) -> EmojiMode {
    if matches.get_flag("no-emoji") || matches.get_one::<bool>("emoji") == Some(&false) {
        EmojiMode::Disabled
    } else {
        EmojiMode::Enabled
    }
}

/// `NO_COLOR` counts only when it has a value (https://no-color.org).
fn no_color_requested(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

pub fn execute_matches(matches: &ArgMatches) -> crate::error::Result<()> {
    let settings = settings_from_matches(matches)?;
    let style = settings.config.output_style(
        no_color_requested(std::env::var_os("NO_COLOR").as_deref()),
        std::io::stdout().is_terminal(),
    );

    match matches.subcommand() {
        Some(("init", sub_matches)) => init::execute(sub_matches, settings, style),
        Some(("add", sub_matches)) => mutate::execute_add(sub_matches, settings, style),
        Some(("rm", sub_matches)) => mutate::execute_rm(sub_matches, settings, style),
        Some(("bootstrap", _)) => bootstrap::execute(settings, style),
        Some(("cd", _)) => cd::execute(settings, style),
        Some(("list", sub_matches)) => list::execute(sub_matches, settings, style),
        Some(("status", _)) => status::execute(settings, style),
        Some(("diff", _)) => sync::execute_diff(settings, style),
        Some(("push", sub_matches)) => sync::execute_push(sub_matches, settings, style),
        Some(("pull", sub_matches)) => sync::execute_pull(sub_matches, settings, style),
        Some(("doctor", sub_matches)) => doctor::execute(sub_matches, settings, style),
        Some(("completion", sub_matches)) => completion::execute(sub_matches, style),
        Some((name, _)) => Err(LnkError::not_implemented(name)),
        // Only global flags were given.
        None if settings.quiet => Ok(()),
        None => command()
            .print_long_help()
            .map_err(|err| LnkError::filesystem(format!("failed to write output: {err}"))),
    }
}

/// An explicit `--host` must name a host; an empty one is an error.
fn host_scope(matches: &ArgMatches) -> crate::error::Result<HostScope> {
    match matches.get_one::<String>("host") {
        Some(host) => Ok(HostScope::Host(HostName::new(host.as_str())?)),
        None => Ok(HostScope::Common),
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
            no_color_requested(std::env::var_os("NO_COLOR").as_deref()),
            std::io::stderr().is_terminal(),
        ),
        Err(_) => output::OutputStyle {
            colors: false,
            emoji: emoji_mode(matches).enabled(),
        },
    }
}

#[cfg(test)]
mod tests;
