use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
};

use clap::{Arg, ArgAction, ArgMatches, Command, builder::NonEmptyStringValueParser};

use super::render;
use crate::{
    config::CliSettings,
    error::{LnkError, Result},
    mutate::{AddInfo, AddMode, MutationService},
    output,
    paths::{
        DisplayPath, HostScope, ManagedPathContext, RepoPath, display_source_path, home_dir,
        home_dir_opt,
    },
};

const DISPLAY_LIMIT: usize = 5;
/// Return to the line start and erase the previous progress text.
const CLEAR_LINE: &str = "\r\x1b[K";

pub(super) fn add_command() -> Command {
    Command::new("add")
        .about("✨ add files to lnk management")
        .disable_help_subcommand(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("host")
                .long("host")
                .short('H')
                .value_name("hostname")
                .num_args(1)
                .help("manage file for specific host"),
        )
        .arg(
            Arg::new("recursive")
                .long("recursive")
                .short('r')
                .action(ArgAction::SetTrue)
                .help("add directory contents individually"),
        )
        .arg(
            Arg::new("dry-run")
                .long("dry-run")
                .short('n')
                .action(ArgAction::SetTrue)
                .help("show what would be added without making changes"),
        )
        .arg(
            Arg::new("files")
                .value_name("file")
                .num_args(1..)
                .required(true)
                .value_parser(NonEmptyStringValueParser::new())
                .help("files or directories to add"),
        )
}

pub(super) fn rm_command() -> Command {
    Command::new("rm")
        .about("🗑️ remove a file from lnk management")
        .disable_help_subcommand(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("host")
                .long("host")
                .short('H')
                .value_name("hostname")
                .num_args(1)
                .help("remove file from specific host configuration"),
        )
        .arg(
            Arg::new("force")
                .long("force")
                .short('f')
                .action(ArgAction::SetTrue)
                .help("tracking cleanup only without restoring the original file"),
        )
        .arg(
            Arg::new("file")
                .value_name("file")
                .num_args(1)
                .required(true)
                .value_parser(NonEmptyStringValueParser::new())
                .help("file to remove"),
        )
}

pub(super) fn execute_add(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let scope = super::host_scope(matches)?;
    let mode = if matches.get_flag("recursive") {
        AddMode::Recursive
    } else {
        AddMode::AsGiven
    };
    let files = matches
        .get_many::<String>("files")
        .ok_or_else(|| LnkError::filesystem("at least one file is required"))?
        .cloned()
        .collect::<Vec<_>>();

    let service = MutationService::new(repo_path.clone(), scope.clone());
    let stdout = std::io::stdout();
    let terminal = stdout.is_terminal();
    let mut writer = output::Writer::new(stdout, style, settings.quiet);

    if matches.get_flag("dry-run") {
        let preview = service.preview_add(&files, mode)?;
        write_preview(&mut writer, mode, &preview);
        return super::output_result(&writer);
    }

    let home = home_dir_opt();
    let mut showed_progress = false;
    let mut progress = |current: usize, total: usize, path: &Path| {
        showed_progress = true;
        let path = display_source_path(path, home.as_deref());
        writer
            .write_str(CLEAR_LINE)
            .write(
                output::Message::new(format!("Processing {current}/{total}: {path}")).emoji("⏳"),
            )
            .flush();
    };
    let result = if terminal && !settings.quiet {
        service.add(&files, mode, Some(&mut progress))
    } else {
        service.add(&files, mode, None)
    };
    if showed_progress {
        writer.write_str(CLEAR_LINE).flush();
    }

    let info = result?;
    write_add_result(
        &mut writer,
        &display_context(repo_path, scope)?,
        mode,
        &info,
    )?;
    super::output_result(&writer)
}

pub(super) fn execute_rm(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let scope = super::host_scope(matches)?;
    let file = matches
        .get_one::<String>("file")
        .ok_or_else(|| LnkError::filesystem("file is required"))?;
    let service = MutationService::new(repo_path.clone(), scope.clone());
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if matches.get_flag("force") {
        let info = service.remove_force(file)?;
        let context = display_context(repo_path, scope)?;
        let base = base_name(&info.source);
        writer
            .writeln(
                output::bold(format!(
                    "Force removed {base} from lnk{}",
                    render::host_suffix(&context.host_scope)
                ))
                .emoji("🗑️"),
            )
            .write_str("   ")
            .writeln(
                output::Message::new(
                    "Tracking cleanup only - no file was restored to your home directory",
                )
                .emoji("📋"),
            );
        if let Some(kept) = info.kept {
            writer.write_str("   ").writeln(output::info(format!(
                "Left in place, not a link into this configuration: {}",
                display_source_path(kept, Some(&context.home_dir))
            )));
        }
    } else {
        let info = service.remove(file)?;
        let context = display_context(repo_path, scope)?;
        let base = base_name(&info.source);
        writer
            .writeln(
                output::bold(format!(
                    "Removed {base} from lnk{}",
                    render::host_suffix(&context.host_scope)
                ))
                .emoji("🗑️"),
            )
            .write_str("   ")
            .write(
                output::Message::new(
                    DisplayPath::new(&info.storage_path, Some(&context.home_dir)).to_string(),
                )
                .emoji("↩️"),
            )
            .write_str(" → ")
            .writeln(output::colored(
                display_source_path(&info.source, Some(&context.home_dir)).to_string(),
                output::COLOR_CYAN,
            ))
            .write_str("   ")
            .writeln(output::Message::new("Original file restored").emoji("📄"));
        render::leftover_notice(&mut writer, info.leftover);
    }

    super::output_result(&writer)
}

fn write_preview<W: Write>(writer: &mut output::Writer<W>, mode: AddMode, files: &[PathBuf]) {
    let how = match mode {
        AddMode::Recursive => " recursively",
        AddMode::AsGiven => "",
    };
    writer.writeln(output::bold(format!("Would add {} files{how}:", files.len())).emoji("🔍"));
    let home = home_dir_opt();
    for file in files {
        writer.write_str("   ").writeln(
            output::Message::new(display_source_path(file, home.as_deref()).to_string())
                .emoji("📄"),
        );
    }
    writer
        .write_str("\n")
        .writeln(output::info("To proceed: run without --dry-run flag"));
}

fn write_add_result<W: Write>(
    writer: &mut output::Writer<W>,
    context: &ManagedPathContext,
    mode: AddMode,
    info: &AddInfo,
) -> Result<()> {
    let count = info.files.len();
    let summary = match (info.files.as_slice(), mode) {
        (_, AddMode::Recursive) => format!("Added {count} files recursively to lnk"),
        ([file], AddMode::AsGiven) => format!("Added {} to lnk", base_name(file)),
        (_, AddMode::AsGiven) => format!("Added {count} items to lnk"),
    };
    writer.writeln(output::sparkles(format!(
        "{summary}{}",
        render::host_suffix(&context.host_scope)
    )));

    for file in info.files.iter().take(DISPLAY_LIMIT) {
        writer
            .write_str("   ")
            .write(output::link(
                display_source_path(file, Some(&context.home_dir)).to_string(),
            ))
            .write_str(" → ")
            .writeln(output::colored(
                context.display_storage_path_for(file)?.to_string(),
                output::COLOR_CYAN,
            ));
    }
    if count > DISPLAY_LIMIT {
        writer.write_str("   ").writeln(output::colored(
            format!("... and {} more files", count - DISPLAY_LIMIT),
            output::COLOR_GRAY,
        ));
    }
    render::leftover_notice(writer, info.leftovers.iter().cloned());

    writer
        .write_str("   ")
        .write(output::Message::new("Use ").emoji("📝"))
        .write(output::bold("lnk push"))
        .write_str(" to sync to remote\n");
    Ok(())
}

fn base_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// For absolute paths only: a finished change must not fail on the current directory.
fn display_context(repo_path: RepoPath, host_scope: HostScope) -> Result<ManagedPathContext> {
    let home_dir = home_dir()?;
    Ok(ManagedPathContext {
        repo_path,
        host_scope,
        current_dir: home_dir.clone(),
        home_dir,
    })
}
