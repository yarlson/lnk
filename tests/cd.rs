mod common;

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use common::{Sandbox, TestDir, assert_failure, assert_success, combined_output, git, lnk_command};

fn configure_test_shell(command: &mut Command) {
    #[cfg(unix)]
    command.env("SHELL", "/bin/sh");
    #[cfg(windows)]
    command.env("COMSPEC", "cmd.exe");
}

fn run_shell_script(mut command: Command, script: &str) -> Output {
    configure_test_shell(&mut command);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn write_marker_script(filename: &str, value: &str) -> String {
    #[cfg(unix)]
    {
        format!("printf '%s' '{value}' > '{filename}'\n")
    }
    #[cfg(windows)]
    {
        format!("echo {value}>\"{filename}\"\r\nexit 0\r\n")
    }
}

fn exit_script(code: i32) -> String {
    #[cfg(unix)]
    {
        format!("exit {code}\n")
    }
    #[cfg(windows)]
    {
        format!("exit {code}\r\n")
    }
}

fn stdout_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn cd_starts_shell_in_repository_and_prints_notice() {
    let sandbox = Sandbox::new("lnk-cd-enter");
    let repo = sandbox.home_path(".config/lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);

    let mut command = sandbox.command(&["cd"]);
    command.env("LNK_HOME", &repo);
    let output = run_shell_script(command, &write_marker_script("entered.txt", "inside"));

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join("entered.txt")).unwrap().trim(),
        "inside"
    );
    let stdout = stdout_text(&output);
    assert!(stdout.contains("📂"), "{stdout}");
    assert!(
        stdout.contains("Opening shell in ~/.config/lnk"),
        "{stdout}"
    );
    assert!(stdout.contains("exit"), "{stdout}");
    assert!(output.stderr.is_empty(), "{}", stderr_text(&output));
}

#[test]
fn cd_propagates_shell_exit_code_without_lnk_error() {
    let sandbox = Sandbox::new("lnk-cd-exit");

    let output = run_shell_script(sandbox.command(&["cd"]), &exit_script(7));

    assert_eq!(output.status.code(), Some(7));
    assert!(output.stderr.is_empty(), "{}", stderr_text(&output));
}

#[test]
fn cd_requires_initialized_repository() {
    let root = TestDir::new("lnk-cd-uninit");
    let missing = root.join("missing");
    let plain = root.join("plain");
    fs::create_dir_all(&plain).unwrap();

    for path in [&missing, &plain] {
        let mut command = lnk_command(path, &["--no-emoji", "cd"]);
        configure_test_shell(&mut command);
        let output = command.env("NO_COLOR", "1").output().unwrap();

        assert_eq!(output.status.code(), Some(1));
        let text = combined_output(&output);
        assert!(text.contains("not initialized"), "{text}");
        assert!(text.contains("lnk init"), "{text}");
    }
}

#[test]
fn cd_enters_repository_even_when_git_metadata_is_unreadable() {
    let root = TestDir::new("lnk-cd-broken-git");
    let repo = root.join("lnk");
    fs::create_dir_all(repo.join(".git")).unwrap();

    let output = run_shell_script(
        lnk_command(&repo, &["--no-emoji", "cd"]),
        &write_marker_script("repair.txt", "ok"),
    );

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join("repair.txt")).unwrap().trim(),
        "ok"
    );
}

#[test]
fn cd_reports_missing_shell_executable() {
    let sandbox = Sandbox::new("lnk-cd-bad-shell");
    let missing = sandbox.root.join("no-such-shell");
    let mut command = sandbox.command(&["--no-emoji", "cd"]);

    #[cfg(unix)]
    command.env("SHELL", &missing);
    #[cfg(windows)]
    command.env("COMSPEC", &missing);

    let output = command.output().unwrap();

    assert_eq!(output.status.code(), Some(1));
    let err = stderr_text(&output);
    assert!(err.contains("failed to start shell"), "{err}");
    assert!(err.contains("no-such-shell"), "{err}");
    #[cfg(unix)]
    assert!(err.contains("SHELL"), "{err}");
    #[cfg(windows)]
    assert!(err.contains("COMSPEC"), "{err}");
}

#[test]
fn cd_respects_quiet_and_styling_flags() {
    let sandbox = Sandbox::new("lnk-cd-flags");

    let no_emoji = run_shell_script(sandbox.command(&["--no-emoji", "cd"]), &exit_script(0));
    assert_success(&no_emoji);
    let no_emoji_stdout = stdout_text(&no_emoji);
    assert!(
        no_emoji_stdout.contains("Opening shell in"),
        "{no_emoji_stdout}"
    );
    assert!(!no_emoji_stdout.contains("📂"), "{no_emoji_stdout}");
    assert!(!no_emoji_stdout.contains("💡"), "{no_emoji_stdout}");

    let colored = run_shell_script(
        sandbox.command(&["--colors", "always", "cd"]),
        &exit_script(0),
    );
    assert_success(&colored);
    assert!(stdout_text(&colored).contains("\x1b["));

    #[cfg(unix)]
    let quiet_script = "echo quiet-body\n";
    #[cfg(windows)]
    let quiet_script = "echo quiet-body\r\nexit 0\r\n";

    let quiet = run_shell_script(sandbox.command(&["--quiet", "cd"]), quiet_script);
    assert_success(&quiet);
    let quiet_stdout = stdout_text(&quiet);
    assert!(!quiet_stdout.contains("Opening shell"), "{quiet_stdout}");
    assert!(quiet_stdout.contains("quiet-body"), "{quiet_stdout}");
    assert!(quiet.stderr.is_empty(), "{}", stderr_text(&quiet));
}

#[test]
fn cd_resolves_xdg_and_default_home_paths() {
    let root = TestDir::new("lnk-cd-paths");
    let home = root.join("home");
    let xdg = root.join("xdg");
    let xdg_repo = xdg.join("lnk");
    let default_repo = home.join(".config").join("lnk");
    fs::create_dir_all(&xdg_repo).unwrap();
    fs::create_dir_all(&default_repo).unwrap();
    git(&xdg_repo, &["init", "-b", "main"]);
    git(&default_repo, &["init", "-b", "main"]);

    let mut xdg_cmd = Command::new(env!("CARGO_BIN_EXE_lnk"));
    xdg_cmd
        .args(["--quiet", "cd"])
        .current_dir(&home)
        .env_remove("LNK_HOME")
        .env("XDG_CONFIG_HOME", &xdg)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("NO_COLOR", "1");
    assert_success(&run_shell_script(
        xdg_cmd,
        &write_marker_script("from-xdg.txt", "xdg"),
    ));
    assert_eq!(
        fs::read_to_string(xdg_repo.join("from-xdg.txt"))
            .unwrap()
            .trim(),
        "xdg"
    );

    let mut home_cmd = Command::new(env!("CARGO_BIN_EXE_lnk"));
    home_cmd
        .args(["--quiet", "cd"])
        .current_dir(&home)
        .env_remove("LNK_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("NO_COLOR", "1");
    assert_success(&run_shell_script(
        home_cmd,
        &write_marker_script("from-home.txt", "home"),
    ));
    assert_eq!(
        fs::read_to_string(default_repo.join("from-home.txt"))
            .unwrap()
            .trim(),
        "home"
    );
}

#[test]
fn cd_handles_spaces_and_unicode_in_repo_path() {
    let root = TestDir::new("lnk-cd-unicode");
    let repo = root.join("my dotfiles café").join("lnk");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);

    let output = run_shell_script(
        lnk_command(&repo, &["--quiet", "cd"]),
        &write_marker_script("ok.txt", "unicode"),
    );

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(repo.join("ok.txt")).unwrap().trim(),
        "unicode"
    );
}

#[test]
fn cd_normalizes_relative_lnk_home_so_nested_lnk_works() {
    let root = TestDir::new("lnk-cd-relative-home");
    let repo = root.join("rel-dotfiles");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);

    let lnk_bin = env!("CARGO_BIN_EXE_lnk");
    #[cfg(unix)]
    let script = "\"$LNK_TEST_BIN\" --no-emoji status\n";
    #[cfg(windows)]
    let script = "\"%LNK_TEST_BIN%\" --no-emoji status\r\nexit %errorlevel%\r\n";

    let mut command = lnk_command(Path::new("rel-dotfiles"), &["--quiet", "cd"]);
    command
        .current_dir(root.join("."))
        .env("LNK_TEST_BIN", lnk_bin);
    let output = run_shell_script(command, script);

    assert_success(&output);
    let stdout = stdout_text(&output);
    assert!(stdout.contains("Working tree is clean"), "{stdout}");
}

#[test]
fn cd_clears_git_repository_overrides_and_preserves_other_env() {
    let sandbox = Sandbox::new("lnk-cd-git-env");
    let other_repo = sandbox.root.join("other-git");
    fs::create_dir_all(&other_repo).unwrap();
    git(&other_repo, &["init", "-b", "main"]);

    let mut command = sandbox.command(&["--quiet", "cd"]);
    command
        .env("GIT_DIR", other_repo.join(".git"))
        .env("GIT_WORK_TREE", &other_repo)
        .env("GIT_INDEX_FILE", other_repo.join(".git/index"))
        .env("GIT_COMMON_DIR", other_repo.join(".git"))
        .env("GIT_OBJECT_DIRECTORY", other_repo.join(".git/objects"))
        .env(
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            other_repo.join(".git/objects"),
        )
        .env("GIT_NAMESPACE", "bogus")
        .env("GIT_SHALLOW_FILE", other_repo.join(".git/shallow"))
        .env("GIT_CONFIG", other_repo.join(".git/config"))
        .env("LNK_TEST_KEEP", "kept");

    #[cfg(unix)]
    let script = "\
printf 'git_dir=%s\\n' \"${GIT_DIR-unset}\"
printf 'git_work_tree=%s\\n' \"${GIT_WORK_TREE-unset}\"
printf 'git_index_file=%s\\n' \"${GIT_INDEX_FILE-unset}\"
printf 'git_common_dir=%s\\n' \"${GIT_COMMON_DIR-unset}\"
printf 'git_object_dir=%s\\n' \"${GIT_OBJECT_DIRECTORY-unset}\"
printf 'git_alt_obj=%s\\n' \"${GIT_ALTERNATE_OBJECT_DIRECTORIES-unset}\"
printf 'git_namespace=%s\\n' \"${GIT_NAMESPACE-unset}\"
printf 'git_shallow=%s\\n' \"${GIT_SHALLOW_FILE-unset}\"
printf 'git_config=%s\\n' \"${GIT_CONFIG-unset}\"
printf 'keep=%s\\n' \"${LNK_TEST_KEEP-unset}\"
git rev-parse --show-toplevel
";
    #[cfg(windows)]
    let script = "\
echo keep=%LNK_TEST_KEEP%
git rev-parse --show-toplevel
exit %errorlevel%
";

    let output = run_shell_script(command, script);
    assert_success(&output);
    let stdout = stdout_text(&output);

    #[cfg(unix)]
    for expected in [
        "git_dir=unset",
        "git_work_tree=unset",
        "git_index_file=unset",
        "git_common_dir=unset",
        "git_object_dir=unset",
        "git_alt_obj=unset",
        "git_namespace=unset",
        "git_shallow=unset",
        "git_config=unset",
    ] {
        assert!(
            stdout.contains(expected),
            "missing {expected} in:\n{stdout}"
        );
    }
    assert!(stdout.contains("keep=kept"), "{stdout}");
    let normalized_stdout = stdout.replace('\\', "/").to_lowercase();
    assert!(
        normalized_stdout
            .lines()
            .any(|line| line.trim_end().ends_with("/lnk")),
        "{stdout}"
    );
    assert!(!normalized_stdout.contains("other-git"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn cd_preserves_logical_pwd_through_symlink() {
    let sandbox = Sandbox::new("lnk-cd-symlink");
    let link = sandbox.root.join("repo-link");
    common::symlink_dir(&sandbox.repo, &link);

    let mut command = sandbox.command(&["--quiet", "cd"]);
    command.env("LNK_HOME", &link).env("PWD", &sandbox.home);
    let output = run_shell_script(command, "pwd\npwd -P\n");

    assert_success(&output);
    let stdout = stdout_text(&output);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{stdout}");
    assert_eq!(Path::new(lines[0]), link.as_path());
    assert_eq!(
        Path::new(lines[1]),
        fs::canonicalize(&sandbox.repo).unwrap().as_path()
    );
}

#[cfg(unix)]
#[test]
fn cd_resolves_relative_shell_from_caller_directory_not_repo() {
    let sandbox = Sandbox::new("lnk-cd-rel-shell");
    let caller_shell = sandbox.home.join("custom-shell");
    let repo_shell = sandbox.repo.join("custom-shell");
    fs::write(
        &caller_shell,
        "#!/bin/sh\necho from-caller\necho \"shell=$SHELL\"\n",
    )
    .unwrap();
    fs::write(&repo_shell, "#!/bin/sh\necho from-repo\n").unwrap();
    common::set_mode(&caller_shell, 0o755);
    common::set_mode(&repo_shell, 0o755);

    let output = sandbox
        .command(&["--quiet", "cd"])
        .env("SHELL", "./custom-shell")
        .output()
        .unwrap();

    assert_success(&output);
    let stdout = stdout_text(&output);
    assert!(stdout.contains("from-caller"), "{stdout}");
    assert!(!stdout.contains("from-repo"), "{stdout}");
    assert!(
        stdout.contains(&format!(
            "shell={}",
            sandbox.home.join("./custom-shell").display()
        )),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn cd_bare_shell_name_never_executes_file_inside_repo_via_relative_path() {
    let sandbox = Sandbox::new("lnk-cd-bare-path");
    let repo_tool = sandbox.repo.join("repo-only-shell");
    fs::write(&repo_tool, "#!/bin/sh\necho pwned\n").unwrap();
    common::set_mode(&repo_tool, 0o755);

    let output = sandbox
        .command(&["--no-emoji", "cd"])
        .env("SHELL", "repo-only-shell")
        .env("PATH", ".:/usr/bin:/bin")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let err = stderr_text(&output);
    assert!(err.contains("failed to start shell"), "{err}");
    assert!(!stdout_text(&output).contains("pwned"));
}

#[test]
fn cd_reports_broken_stdout_pipe_without_starting_shell() {
    let sandbox = Sandbox::new("lnk-cd-broken-pipe");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);

    let mut command = sandbox.command(&["cd"]);
    configure_test_shell(&mut command);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child
        .stdin
        .take()
        .unwrap()
        .write_all(write_marker_script("should-not-exist.txt", "bad").as_bytes());
    let output = child.wait_with_output().unwrap();

    assert_failure(&output);
    let err = stderr_text(&output);
    assert!(err.contains("failed to write output"), "{err}");
    assert!(!sandbox.repo.join("should-not-exist.txt").exists());
}

#[cfg(windows)]
#[test]
fn cd_windows_ignores_posix_shell_variable() {
    let sandbox = Sandbox::new("lnk-cd-win-shell");
    let mut command = sandbox.command(&["--quiet", "cd"]);
    command.env("SHELL", "/usr/bin/bash");

    let output = run_shell_script(command, &write_marker_script("win.txt", "ok"));

    assert_success(&output);
    assert_eq!(
        fs::read_to_string(sandbox.repo.join("win.txt"))
            .unwrap()
            .trim(),
        "ok"
    );
}
