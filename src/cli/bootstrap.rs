use std::io::Write;

use clap::Command;

use crate::{
    bootstrap::{BootstrapRunner, ScriptOutput},
    config::CliSettings,
    error::Result,
    output,
    paths::RepoPath,
};

pub(super) fn command() -> Command {
    Command::new("bootstrap")
        .about("🚀 run bootstrap.sh from the lnk repository")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn execute(settings: CliSettings, style: output::OutputStyle) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let runner = BootstrapRunner::new(repo_path);
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    let Some(script) = runner.find_script()? else {
        writer
            .writeln(output::info("No bootstrap script found"))
            .write_str("   ")
            .write(output::Message::new("Create a ").emoji("📝"))
            .write(output::bold("bootstrap.sh"))
            .write_str(" file in your dotfiles repository:\n");
        for line in [
            "#!/bin/bash",
            "echo \"Setting up environment...\"",
            "# Your setup commands here",
        ] {
            writer
                .write_str("      ")
                .writeln(output::colored(line, output::COLOR_GRAY));
        }
        return super::output_result(&writer);
    };

    writer
        .writeln(output::rocket("Running bootstrap script"))
        .write_str("   ")
        .write(output::Message::new("Script: ").emoji("📄"))
        .writeln(output::colored(&script, output::COLOR_CYAN))
        .write_str("\n");
    super::output_result(&writer)?;

    runner.run_script(&script, script_output(&writer))?;

    writer
        .write_str("\n")
        .writeln(output::success("Bootstrap completed successfully!"))
        .write_str("   ")
        .writeln(output::Message::new("Your environment is ready to use").emoji("🎉"));
    super::output_result(&writer)
}

pub(super) fn run_after_clone<W: Write>(
    repo_path: &RepoPath,
    writer: &mut output::Writer<W>,
) -> Result<()> {
    let runner = BootstrapRunner::new(repo_path.clone());
    writer
        .write_str("\n")
        .writeln(output::bold("Looking for bootstrap script...").emoji("🔍"));
    let Some(script) = runner.find_script()? else {
        writer
            .write_str("   ")
            .writeln(output::info("No bootstrap script found"));
        return Ok(());
    };

    writer
        .write_str("   ")
        .write(output::success("Found bootstrap script: "))
        .writeln(output::colored(&script, output::COLOR_CYAN))
        .write_str("\n")
        .writeln(output::rocket("Running bootstrap script..."))
        .write_str("\n");
    super::output_result(writer)?;

    match runner.run_script(&script, script_output(writer)) {
        Ok(()) => {
            writer
                .write_str("\n")
                .writeln(output::success("Bootstrap completed successfully!"));
        }
        Err(err) => {
            writer
                .write_str("\n")
                .writeln(output::warning(
                    "Bootstrap script failed, but repository was initialized successfully",
                ))
                .write_str("   ")
                .write(output::info("You can run it manually with: "))
                .writeln(output::bold("lnk bootstrap"))
                .write_str("   ")
                .write(output::Message::new("Error: ").emoji("🔧"))
                .writeln(output::Message::new(err.to_string()));
        }
    }

    Ok(())
}

fn script_output<W: Write>(writer: &output::Writer<W>) -> ScriptOutput {
    if writer.quiet() {
        ScriptOutput::Discard
    } else {
        ScriptOutput::Inherit
    }
}
