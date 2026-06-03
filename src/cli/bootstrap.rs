use clap::Command;

use crate::{bootstrap::BootstrapRunner, config::CliSettings, output, paths::RepoPath};

pub(super) fn command() -> Command {
    Command::new("bootstrap")
        .about("run bootstrap.sh from the lnk repository")
        .disable_help_subcommand(true)
        .arg_required_else_help(false)
}

pub(super) fn execute(
    settings: CliSettings,
    style: output::OutputStyle,
) -> crate::error::Result<()> {
    let repo_path = RepoPath::from_env();
    let runner = BootstrapRunner::new(repo_path);
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);
    let Some(script) = runner.find_script()? else {
        writer
            .writeln(output::info("No bootstrap script found"))
            .write_str("   Create a bootstrap.sh file in your dotfiles repository:\n")
            .write_str("      #!/bin/bash\n")
            .write_str("      echo \"Setting up environment...\"\n")
            .write_str("      # Your setup commands here\n");
        super::output_result(&writer)?;
        return Ok(());
    };

    writer
        .writeln(output::Message::new("Running bootstrap script"))
        .write_str("   Script: ")
        .writeln(output::colored(&script, output::COLOR_CYAN))
        .write_str("\n");
    super::output_result(&writer)?;

    runner.run_script_inherited(&script)?;

    writer
        .write_str("\n")
        .writeln(output::Message::new("Bootstrap completed successfully!"));
    super::output_result(&writer)
}

pub(super) fn run_after_clone<W: std::io::Write>(
    repo_path: &RepoPath,
    writer: &mut output::Writer<W>,
) -> crate::error::Result<()> {
    let runner = BootstrapRunner::new(repo_path.clone());
    writer
        .write_str("\n")
        .writeln(output::Message::new("Looking for bootstrap script..."));
    let Some(script) = runner.find_script()? else {
        writer
            .write_str("   ")
            .writeln(output::info("No bootstrap script found"));
        return Ok(());
    };

    writer
        .write_str("   Found bootstrap script: ")
        .writeln(output::colored(&script, output::COLOR_CYAN))
        .writeln(output::Message::new("Running bootstrap script..."))
        .write_str("\n");
    super::output_result(writer)?;

    match runner.run_script_inherited(&script) {
        Ok(()) => {
            writer
                .write_str("\n")
                .writeln(output::Message::new("Bootstrap completed successfully!"));
        }
        Err(err) => {
            writer
                .write_str("\n")
                .writeln(output::info(
                    "Bootstrap script failed, but repository was initialized successfully",
                ))
                .write_str("   You can run it manually with: lnk bootstrap\n")
                .write_str("   Error: ")
                .writeln(output::Message::new(err.to_string()));
        }
    }

    Ok(())
}
