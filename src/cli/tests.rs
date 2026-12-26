use std::ffi::{OsStr, OsString};

use clap::error::ErrorKind;

use super::{command, no_color_requested, parse, quiet_requested, settings_from_matches, version};
use crate::config::ColorMode;
use crate::error::ErrorKind as LnkErrorKind;

fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

#[test]
fn help_names_lnk_and_shows_examples() {
    let help = command().render_long_help().to_string();

    assert!(help.contains("lnk"));
    assert!(help.contains("Git-native dotfiles management"));
    assert!(help.contains("Examples:"));
}

#[test]
fn version_uses_build_version() {
    for flag in ["--version", "-v"] {
        let err = command()
            .try_get_matches_from(["lnk", flag])
            .expect_err("version flag should print and exit");

        assert_eq!(err.kind(), ErrorKind::DisplayVersion);
        assert!(err.to_string().contains(version()));
    }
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
fn emoji_flag_accepts_an_optional_value() {
    for (flag, enabled) in [
        ("--emoji", true),
        ("--emoji=true", true),
        ("--emoji=false", false),
    ] {
        let matches = parse(&args(&["lnk", flag, "list"])).unwrap();

        let settings = settings_from_matches(&matches).unwrap();

        assert_eq!(
            settings.config.output_style(false, false).emoji,
            enabled,
            "{flag}"
        );
    }
}

#[test]
fn emoji_flags_are_mutually_exclusive_at_any_level() {
    for values in [
        &["lnk", "--emoji", "--no-emoji"][..],
        &["lnk", "--emoji", "list", "--no-emoji"],
        &["lnk", "--no-emoji", "list", "--emoji"],
    ] {
        let err = parse(&args(values)).unwrap_err();

        assert_eq!(err.kind(), ErrorKind::ArgumentConflict, "{values:?}");
    }
}

#[test]
fn quiet_is_read_from_unparsed_arguments() {
    for quiet in [
        &["-q"][..],
        &["add", "--quiet"],
        &["add", "-nq"],
        &["add", "-rq", "init"],
        &["init", "-qr", "url"],
        &["--colors", "init", "add", "-rq"],
    ] {
        assert!(quiet_requested(&args(quiet)), "{quiet:?}");
    }
    for loud in [
        &["add", "--", "-q"][..],
        &["add", "-Hqa"],
        &["--quietly"],
        &["init", "-rq"],
        &["--colors", "never", "init", "-rq"],
    ] {
        assert!(!quiet_requested(&args(loud)), "{loud:?}");
    }
}

#[test]
fn empty_no_color_is_ignored() {
    assert!(!no_color_requested(None));
    assert!(!no_color_requested(Some(OsStr::new(""))));
    assert!(no_color_requested(Some(OsStr::new("1"))));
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

#[test]
fn cd_command_accepts_no_positional_arguments() {
    let matches = command().try_get_matches_from(["lnk", "cd"]).unwrap();
    assert_eq!(matches.subcommand_name(), Some("cd"));

    let err = command()
        .try_get_matches_from(["lnk", "cd", "extra"])
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::UnknownArgument);
}
