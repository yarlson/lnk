use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
};

use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::{
    config::CliSettings,
    error::{LnkError, Result},
    mutate::{AddInfo, MutationService},
    output,
    paths::{HostName, HostScope, ManagedPathContext, RepoPath, display_source_path},
};

const DISPLAY_LIMIT: usize = 5;

pub(super) fn add_command() -> Command {
    Command::new("add")
        .about("add files to lnk management")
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
                .allow_hyphen_values(true)
                .help("files or directories to add"),
        )
}

pub(super) fn rm_command() -> Command {
    Command::new("rm")
        .about("remove a file from lnk management")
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
                .allow_hyphen_values(true)
                .help("file to remove"),
        )
}

pub(super) fn execute_add(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let host = matches.get_one::<String>("host").map(String::as_str);
    let recursive = matches.get_flag("recursive");
    let dry_run = matches.get_flag("dry-run");
    let files = matches
        .get_many::<String>("files")
        .ok_or_else(|| LnkError::filesystem("at least one file is required"))?
        .cloned()
        .collect::<Vec<_>>();

    let service = MutationService::new(repo_path.clone(), host_scope_or_common(host)?);
    let stdout = std::io::stdout();
    let terminal = stdout.is_terminal();
    let mut writer = output::Writer::new(stdout, style, settings.quiet);

    if dry_run {
        let preview = service.preview_add(&files, recursive)?;
        write_preview(&mut writer, recursive, &preview);
        return super::output_result(&writer);
    }

    let mut progress = |current: usize, total: usize, path: &Path| {
        print!("\rProcessing {current}/{total}: {}", path.display());
        let _ = std::io::stdout().flush();
    };
    let info = if terminal && !settings.quiet {
        service.add(&files, recursive, Some(&mut progress))?
    } else {
        service.add(&files, recursive, None)?
    };
    if terminal && recursive && !settings.quiet {
        writer.write_str("\r");
    }

    write_add_result(&mut writer, repo_path, host, recursive, &files, &info)?;
    super::output_result(&writer)
}

pub(super) fn execute_rm(
    matches: &ArgMatches,
    settings: CliSettings,
    style: output::OutputStyle,
) -> Result<()> {
    let repo_path = RepoPath::from_env();
    let host = matches.get_one::<String>("host").map(String::as_str);
    let file = matches
        .get_one::<String>("file")
        .ok_or_else(|| LnkError::filesystem("file is required"))?;
    let service = MutationService::new(repo_path.clone(), host_scope_or_common(host)?);
    let mut writer = output::Writer::new(std::io::stdout(), style, settings.quiet);

    if matches.get_flag("force") {
        service.remove_force(file)?;
        write_force_remove_result(&mut writer, host, file);
    } else {
        service.remove(file)?;
        write_remove_result(&mut writer, repo_path, host, file)?;
    }

    super::output_result(&writer)
}

fn write_preview<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    recursive: bool,
    files: &[PathBuf],
) {
    if recursive {
        writer.writeln(output::Message::new(format!(
            "Would add {} files recursively:",
            files.len()
        )));
    } else {
        writer.writeln(output::Message::new(format!(
            "Would add {} files:",
            files.len()
        )));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    for file in files {
        writer.write_str("   ").writeln(output::Message::new(
            display_source_path(file, home.as_deref()).to_string(),
        ));
    }
    writer
        .write_str("\n")
        .writeln(output::info("To proceed: run without --dry-run flag"));
}

fn write_add_result<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: RepoPath,
    host: Option<&str>,
    recursive: bool,
    inputs: &[String],
    info: &AddInfo,
) -> Result<()> {
    if recursive {
        write_add_heading(
            writer,
            host,
            &format!("Added {} files recursively to lnk", info.files.len()),
        );
        write_added_files(writer, repo_path, host, &info.files)?;
    } else if info.files.len() == 1 {
        let file = inputs.first().map(String::as_str).unwrap_or_default();
        let base = Path::new(file)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(file);
        write_add_heading(writer, host, &format!("Added {base} to lnk"));
        write_path_mapping(writer, repo_path, host, Path::new(file))?;
    } else {
        write_add_heading(
            writer,
            host,
            &format!("Added {} items to lnk", info.files.len()),
        );
        write_added_files(writer, repo_path, host, &info.files)?;
    }

    writer
        .write_str("   ")
        .writeln(output::Message::new("Use lnk push to sync to remote"));
    Ok(())
}

fn write_add_heading<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    text: &str,
) {
    match host {
        Some(host) => writer.writeln(output::Message::new(format!("{text} (host: {host})"))),
        None => writer.writeln(output::Message::new(text)),
    };
}

fn write_added_files<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: RepoPath,
    host: Option<&str>,
    files: &[PathBuf],
) -> Result<()> {
    for file in files.iter().take(DISPLAY_LIMIT) {
        write_path_mapping(writer, repo_path.clone(), host, file)?;
    }
    if files.len() > DISPLAY_LIMIT {
        writer
            .write_str("   ")
            .writeln(output::Message::new(format!(
                "... and {} more files",
                files.len() - DISPLAY_LIMIT
            )));
    }
    Ok(())
}

fn write_path_mapping<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: RepoPath,
    host: Option<&str>,
    source: &Path,
) -> Result<()> {
    let ctx = display_context(repo_path, host)?;
    let source_display = display_source_path(absolute_path(source)?, Some(&ctx.home_dir));
    let storage_display = ctx.display_storage_path_for(source);
    writer
        .write_str("   ")
        .write(output::Message::new(source_display.to_string()))
        .write_str(" -> ")
        .writeln(output::colored(
            storage_display.to_string(),
            output::COLOR_CYAN,
        ));
    Ok(())
}

fn write_remove_result<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    repo_path: RepoPath,
    host: Option<&str>,
    file: &str,
) -> Result<()> {
    let base = Path::new(file)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(file);
    match host {
        Some(host) => writer.writeln(output::Message::new(format!(
            "Removed {base} from lnk (host: {host})"
        ))),
        None => writer.writeln(output::Message::new(format!("Removed {base} from lnk"))),
    };
    let ctx = display_context(repo_path, host)?;
    writer
        .write_str("   ")
        .write(output::Message::new(
            ctx.display_storage_path_for(file).to_string(),
        ))
        .write_str(" -> ")
        .writeln(output::colored(file, output::COLOR_CYAN))
        .write_str("   ")
        .writeln(output::Message::new("Original file restored"));
    Ok(())
}

fn write_force_remove_result<W: std::io::Write>(
    writer: &mut output::Writer<W>,
    host: Option<&str>,
    file: &str,
) {
    let base = Path::new(file)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(file);
    match host {
        Some(host) => writer.writeln(output::Message::new(format!(
            "Force removed {base} from lnk (host: {host})"
        ))),
        None => writer.writeln(output::Message::new(format!(
            "Force removed {base} from lnk"
        ))),
    };
    writer.write_str("   ").writeln(output::Message::new(
        "Tracking cleanup only - no file was restored to your home directory",
    ));
}

fn display_context(repo_path: RepoPath, host: Option<&str>) -> Result<ManagedPathContext> {
    Ok(ManagedPathContext {
        repo_path,
        host_scope: host_scope_or_common(host)?,
        home_dir: std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| LnkError::environment("home directory is unavailable"))?,
        current_dir: std::env::current_dir().map_err(|err| {
            LnkError::environment(format!("failed to get current directory: {err}"))
        })?,
    })
}

fn host_scope_or_common(host: Option<&str>) -> Result<HostScope> {
    match host {
        Some(host) if !host.is_empty() => Ok(HostScope::Host(HostName::new(host)?)),
        _ => Ok(HostScope::Common),
    }
}

fn absolute_path(path: &Path) -> Result<PathBuf> {
    let current_dir = std::env::current_dir()
        .map_err(|err| LnkError::environment(format!("failed to get current directory: {err}")))?;
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        current_dir.join(path)
    })
}
