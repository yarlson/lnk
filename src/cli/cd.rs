use clap::Command;

use super::render;
use crate::{cd::RepoShell, config::CliSettings, error::Result, output};

pub(super) fn command() -> Command {
    Command::new("cd")
        .about("📂 open a shell in the lnk repository")
        .after_help(
            "Run 'exit' to return to your previous shell.\n\
             With --quiet, lnk's opening notice is suppressed while the shell runs normally.",
        )
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn execute(settings: CliSettings, style: output::OutputStyle) -> Result<()> {
    let shell = RepoShell::from_env()?;
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    writer
        .write(output::bold("Opening shell in ").emoji("📂"))
        .writeln(output::colored(
            render::repo_display(shell.repo_path()).as_str(),
            output::COLOR_CYAN,
        ))
        .write_str("   ")
        .write(output::info("Run "))
        .write(output::bold("exit"))
        .write_str(" to return to your previous shell\n")
        .flush();
    super::output_result(&writer)?;
    Err(shell.enter())
}
