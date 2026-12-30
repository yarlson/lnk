//! Argument handling, help, styling and the text of command results.
mod common;

use std::fs;

use common::{Sandbox, assert_failure, assert_success, combined_output, is_symlink};

#[test]
fn bare_invocation_prints_help_with_examples_and_succeeds() {
    let sandbox = Sandbox::new("lnk-cli");

    for args in [&[][..], &["--no-emoji"], &["help"]] {
        let text = sandbox.ok(args);
        assert!(text.contains("Examples:"), "{args:?}: {text}");
        assert!(text.contains("Commands:"), "{args:?}: {text}");
    }
    assert!(sandbox.ok(&["help", "add"]).contains("--recursive"));
    assert!(sandbox.ok(&["-v"]).starts_with("lnk "));
}

#[test]
fn flags_are_accepted_after_positional_arguments() {
    let sandbox = Sandbox::new("lnk-cli");
    let file = sandbox.write(".vimrc", "data\n");

    let preview = sandbox.ok(&["add", ".vimrc", "--dry-run"]);
    assert!(preview.contains("Would add 1 files"), "{preview}");
    assert!(!is_symlink(&file));

    assert_eq!(
        sandbox.ok(&["add", ".vimrc", "--host", "work", "--quiet"]),
        ""
    );
    assert_eq!(sandbox.index(".lnk.work"), ".vimrc\n");
    sandbox.ok(&["rm", ".vimrc", "--host", "work"]);

    let text = sandbox.fail(&["add", "--dry-run"]);
    assert!(text.contains("required"), "{text}");
}

#[test]
fn conflicting_emoji_flags_fail_across_the_subcommand() {
    let sandbox = Sandbox::new("lnk-cli");

    let text = sandbox.fail(&["--emoji", "list", "--no-emoji"]);

    assert!(text.contains("cannot be used with"), "{text}");
    assert!(!sandbox.ok(&["--emoji=false", "list"]).contains("📋"));
    assert!(sandbox.ok(&["--emoji", "list"]).contains("📋"));
}

#[test]
fn quiet_silences_argument_errors() {
    let sandbox = Sandbox::new("lnk-cli");

    for args in [
        &["--quiet", "nonsense"][..],
        &["add", "--quiet", "--bogus"],
        &["-q", "list", "--host"],
    ] {
        assert_eq!(sandbox.fail(args), "", "{args:?}");
    }
    assert!(sandbox.fail(&["nonsense"]).contains("nonsense"));
}

#[test]
fn an_empty_host_is_rejected_by_every_command() {
    let sandbox = Sandbox::new("lnk-cli");
    sandbox.write(".vimrc", "data\n");

    for args in [
        &["list", "--host", ""][..],
        &["add", "--host", "", ".vimrc"],
        &["rm", "--host", "", ".vimrc"],
        &["pull", "--host", ""],
        &["doctor", "--host", ""],
    ] {
        let text = sandbox.fail(args);
        assert!(text.contains("hostname is empty"), "{args:?}: {text}");
    }
}

#[test]
fn shows_normalized_home_relative_paths() {
    let sandbox = Sandbox::new("lnk-cli");
    sandbox.write(".vimrc", "data\n");
    fs::create_dir_all(sandbox.home_path("sub")).unwrap();

    let added = sandbox.ok(&["add", "sub/../.vimrc"]);
    assert!(added.contains("~/.vimrc"), "{added}");
    assert!(!added.contains(".."), "{added}");
    let removed = sandbox.ok(&["rm", "./.vimrc"]);
    assert!(!removed.contains("./"), "{removed}");
}

#[test]
fn results_carry_the_original_emoji() {
    let sandbox = Sandbox::new("lnk-cli");
    sandbox.write(".vimrc", "data\n");

    assert!(sandbox.ok(&["add", "--dry-run", ".vimrc"]).contains("🔍"));
    assert!(sandbox.ok(&["add", ".vimrc"]).contains("✨"));
    assert!(sandbox.ok(&["list"]).contains("🔗"));
    assert!(sandbox.ok(&["status"]).contains("✅"));
    assert!(sandbox.ok(&["doctor"]).contains("✅"));
    assert!(sandbox.ok(&["rm", ".vimrc"]).contains("🗑️"));
}

#[test]
fn init_shows_a_home_relative_location() {
    let sandbox = Sandbox::new("lnk-cli");
    let repo = sandbox.home_path(".config/lnk");

    let output = sandbox
        .command(&["--no-emoji", "init"])
        .env("LNK_HOME", &repo)
        .output()
        .unwrap();

    assert_success(&output);
    let text = combined_output(&output);
    assert!(text.contains("Location: ~/.config/lnk"), "{text}");
}

#[test]
fn hosts_that_cannot_name_an_index_file_are_rejected() {
    let sandbox = Sandbox::new("lnk-cli");
    let file = sandbox.write(".vimrc", "data\n");

    for host in [
        "D:evil", "work~", "work.swp", "wo\trk", "wo\nrk", "wo\x1brk",
    ] {
        for args in [
            &["add", "--host", host, ".vimrc"][..],
            &["list", "--host", host],
        ] {
            let text = sandbox.fail(args);
            assert!(text.contains("hostname must not"), "{args:?}: {text}");
        }
        assert!(!is_symlink(&file), "{host:?}");
    }
}

#[test]
fn list_all_does_not_confuse_hosts_that_differ_by_a_space() {
    let sandbox = Sandbox::new("lnk-cli");
    fs::write(sandbox.repo.join(".lnk.work"), ".zshrc\n").unwrap();
    fs::write(sandbox.repo.join(".lnk. work"), ".vimrc\n").unwrap();

    let text = sandbox.ok(&["--no-emoji", "list", "--all"]);

    assert!(text.contains("Host:  work (error:"), "{text}");
    assert_eq!(text.matches(".zshrc").count(), 1, "{text}");
}

#[test]
fn a_missing_repository_is_reported_before_a_missing_home() {
    let sandbox = Sandbox::new("lnk-cli");

    for args in [
        &["add", ".vimrc"][..],
        &["add", "--dry-run", ".vimrc"],
        &["rm", ".vimrc"],
        &["rm", "--force", ".vimrc"],
    ] {
        let output = sandbox
            .command(args)
            .env("LNK_HOME", sandbox.root.join("nothing"))
            .env_remove("HOME")
            .env_remove("USERPROFILE")
            .env_remove("HOMEDRIVE")
            .output()
            .unwrap();
        common::assert_failure(&output);
        let text = combined_output(&output);
        assert!(text.contains("not initialized"), "{args:?}: {text}");
    }
}

#[test]
fn completion_prints_a_script_for_each_shell() {
    let sandbox = Sandbox::new("lnk-cli");

    for (shell, marker) in [
        ("bash", "complete -F _lnk"),
        ("zsh", "#compdef lnk"),
        ("fish", "complete -c lnk"),
        ("powershell", "Register-ArgumentCompleter"),
    ] {
        let output = sandbox.lnk(&["completion", shell]);
        assert_success(&output);
        let script = String::from_utf8(output.stdout).unwrap();
        for expected in [marker, "add", "pull", "cd"] {
            assert!(script.contains(expected), "{shell} lacks {expected}");
        }
    }
}

#[test]
fn quiet_does_not_suppress_the_completion_script() {
    let sandbox = Sandbox::new("lnk-cli");

    let script = sandbox.ok(&["completion", "zsh"]);

    assert!(script.contains("#compdef lnk"), "{script}");
    assert_eq!(sandbox.ok(&["--quiet", "completion", "zsh"]), script);
}

#[test]
fn completion_rejects_an_unknown_shell() {
    let sandbox = Sandbox::new("lnk-cli");

    let output = sandbox.lnk(&["completion", "nosuchshell"]);

    assert_failure(&output);
    assert!(output.stdout.is_empty());
    let text = combined_output(&output);
    assert!(text.contains("nosuchshell"), "{text}");
}

#[test]
fn completion_reports_a_failed_write() {
    let sandbox = Sandbox::new("lnk-cli");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);

    let output = sandbox
        .command(&["completion", "zsh"])
        .stdout(writer)
        .output()
        .unwrap();

    assert_failure(&output);
    let text = combined_output(&output);
    assert!(text.contains("failed to write output"), "{text}");
}
