use clap::{Arg, ArgMatches, Command, value_parser};
use clap_complete::{Shell, generate};

use crate::{
    error::{LnkError, Result},
    output,
};

pub(super) fn command() -> Command {
    Command::new("completion")
        .about("🐚 print a shell completion script")
        .disable_help_subcommand(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("shell")
                .value_name("shell")
                .required(true)
                .value_parser(value_parser!(Shell))
                .help("shell to generate the script for"),
        )
}

pub(super) fn execute(matches: &ArgMatches, style: output::OutputStyle) -> Result<()> {
    let shell = *matches
        .get_one::<Shell>("shell")
        .ok_or_else(|| LnkError::filesystem("shell is required"))?;

    // `generate` panics when a write fails, so it must not write to stdout itself.
    let mut script = Vec::new();
    generate(
        shell,
        &mut super::command(),
        env!("CARGO_PKG_NAME"),
        &mut script,
    );

    // The script is the result of the command, so `--quiet` must not drop it.
    let mut writer = output::Writer::new(std::io::stdout(), style, false);
    writer.write_bytes(&script).flush();
    super::output_result(&writer)
}
