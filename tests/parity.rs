mod common;

use std::{fs, path::Path, process::Output};

use common::{
    TestDir, assert_failure, assert_success, combined_output, git, git_stdout, lnk_command,
    run_lnk, run_lnk_with_home,
};

#[test]
fn readme_command_and_global_option_matrix_matches_rust_binary_help() {
    let readme = include_str!("../README.md");
    let root = TestDir::new("lnk-parity-help");
    let repo = root.join("lnk");

    for spec in [
        CommandSpec::new(
            "init",
            "`init [-r url] [--force] [--no-bootstrap]`",
            &["-r", "--force", "--no-bootstrap"],
        ),
        CommandSpec::new(
            "add",
            "`add [--host H] [--recursive] [--dry-run] <files>`",
            &["--host", "--recursive", "--dry-run"],
        ),
        CommandSpec::new(
            "rm",
            "`rm [--host H] [--force] <file>`",
            &["--host", "--force"],
        ),
        CommandSpec::new("list", "`list [--host H] [--all]`", &["--host", "--all"]),
        CommandSpec::new("status", "`status`", &[]),
        CommandSpec::new("diff", "`diff`", &[]),
        CommandSpec::new("push", "`push [message]`", &[]),
        CommandSpec::new("pull", "`pull [--host H]`", &["--host"]),
        CommandSpec::new(
            "doctor",
            "`doctor [--host H] [--dry-run]`",
            &["--host", "--dry-run"],
        ),
        CommandSpec::new("bootstrap", "`bootstrap`", &[]),
        CommandSpec::new("cd", "`cd`", &[]),
    ] {
        assert!(
            readme.contains(spec.readme_signature),
            "README command table should include {}",
            spec.name
        );

        let output = run_lnk(&repo, &[spec.name, "--help"]);
        assert_success(&output);
        let help = combined_output(&output);
        assert!(
            help.contains(spec.name),
            "help should describe {}",
            spec.name
        );
        for flag in spec.flags {
            assert!(
                help.contains(flag),
                "{} help should include {flag}",
                spec.name
            );
        }
    }

    let root_help = run_lnk(&repo, &["--help"]);
    assert_success(&root_help);
    let root_text = combined_output(&root_help);
    for option in ["--colors", "--emoji", "--no-emoji", "--quiet"] {
        assert!(readme.contains(option), "README should include {option}");
        assert!(
            root_text.contains(option),
            "root help should include {option}"
        );
    }

    assert!(!root_text.contains("not implemented"));
}

struct CommandSpec<'a> {
    name: &'a str,
    readme_signature: &'a str,
    flags: &'a [&'a str],
}

impl<'a> CommandSpec<'a> {
    fn new(name: &'a str, readme_signature: &'a str, flags: &'a [&'a str]) -> Self {
        Self {
            name,
            readme_signature,
            flags,
        }
    }
}

#[test]
fn fresh_repo_push_clone_pull_and_doctor_smoke() {
    let root = TestDir::new("lnk-parity-fresh");
    let remote = root.join("remote.git");
    let repo = root.join("repo");
    let clone = root.join("clone");
    let home = root.join("home");
    let clone_home = root.join("clone-home");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&clone_home).unwrap();
    git(&remote, &["init", "--bare", "--initial-branch=main"]);

    assert_success(&run_lnk_with_home(&repo, &home, &["--no-emoji", "init"]));
    git(&repo, &["remote", "add", "origin", path(&remote)]);
    fs::write(home.join(".bashrc"), "export PATH\n").unwrap();

    let add = run_lnk_with_home(
        &repo,
        &home,
        &["--no-emoji", "add", path(&home.join(".bashrc"))],
    );
    assert_success(&add);
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: added .bashrc"
    );
    assert_eq!(git_stdout(&repo, &["ls-files"]).trim(), ".bashrc\n.lnk");

    let push = run_lnk_with_home(&repo, &home, &["--no-emoji", "push", "fresh smoke"]);
    assert_success(&push);
    assert!(
        git_stdout(&remote, &["log", "--format=%s", "-1", "main"]).contains("lnk: added .bashrc")
    );

    let init_clone = run_lnk_with_home(
        &clone,
        &clone_home,
        &["--no-emoji", "init", "-r", path(&remote), "--no-bootstrap"],
    );
    assert_success(&init_clone);

    let pull = run_lnk_with_home(&clone, &clone_home, &["--no-emoji", "pull"]);
    assert_success(&pull);
    assert_relative_symlink(&clone_home.join(".bashrc"));
    assert_eq!(
        fs::read_to_string(clone_home.join(".bashrc")).unwrap(),
        "export PATH\n"
    );
    assert!(combined_output(&pull).contains("Restored 1 symlink"));

    let doctor = run_lnk_with_home(&clone, &clone_home, &["--no-emoji", "doctor", "--dry-run"]);
    assert_success(&doctor);
    assert!(combined_output(&doctor).contains("No issues found"));
}

#[test]
fn host_add_list_all_and_pull_host_smoke() {
    let root = TestDir::new("lnk-parity-host");
    let remote = root.join("remote.git");
    let repo = root.join("repo");
    let clone = root.join("clone");
    let home = root.join("home");
    let clone_home = root.join("clone-home");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&clone_home).unwrap();
    git(&remote, &["init", "--bare", "--initial-branch=main"]);

    assert_success(&run_lnk_with_home(&repo, &home, &["--no-emoji", "init"]));
    git(&repo, &["remote", "add", "origin", path(&remote)]);
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::write(home.join(".ssh/config"), "Host work\n").unwrap();
    assert_success(&run_lnk_with_home(
        &repo,
        &home,
        &[
            "--no-emoji",
            "add",
            "--host",
            "work",
            path(&home.join(".ssh/config")),
        ],
    ));
    assert_eq!(
        fs::read_to_string(repo.join(".lnk.work")).unwrap(),
        ".ssh/config\n"
    );
    assert_eq!(
        git_stdout(&repo, &["ls-files"]).trim(),
        ".lnk.work\nwork.lnk/.ssh/config"
    );
    assert_success(&run_lnk_with_home(&repo, &home, &["--no-emoji", "push"]));

    assert_success(&run_lnk_with_home(
        &clone,
        &clone_home,
        &["--no-emoji", "init", "-r", path(&remote), "--no-bootstrap"],
    ));
    let list = run_lnk_with_home(&clone, &clone_home, &["--no-emoji", "list", "--all"]);
    assert_success(&list);
    let list_text = combined_output(&list);
    assert!(list_text.contains("Host: work"));
    assert!(list_text.contains(".ssh/config"));

    let pull = run_lnk_with_home(
        &clone,
        &clone_home,
        &["--no-emoji", "pull", "--host", "work"],
    );
    assert_success(&pull);
    assert_relative_symlink(&clone_home.join(".ssh/config"));
    assert_eq!(
        fs::read_to_string(clone_home.join(".ssh/config")).unwrap(),
        "Host work\n"
    );
    assert!(combined_output(&pull).contains("host: work"));
    assert!(
        symlink_target(&clone_home.join(".ssh/config")).ends_with("clone/work.lnk/.ssh/config")
    );
}

#[cfg(unix)]
#[test]
fn bootstrap_clone_auto_run_and_manual_run_smoke() {
    let root = TestDir::new("lnk-parity-bootstrap");
    let remote = common::seed_repo(
        &root,
        "remote",
        &[
            (".lnk", ".bashrc\n"),
            (
                "bootstrap.sh",
                "echo auto-bootstrap\necho auto > auto.txt\n",
            ),
        ],
    );
    let repo = root.join("repo");
    let manual_repo = root.join("manual");

    let auto = run_lnk(&repo, &["--no-emoji", "init", "-r", path(&remote)]);
    assert_success(&auto);
    assert_eq!(fs::read_to_string(repo.join("auto.txt")).unwrap(), "auto\n");
    assert!(combined_output(&auto).contains("Bootstrap completed successfully"));

    fs::create_dir_all(&manual_repo).unwrap();
    git(&manual_repo, &["init", "-b", "main"]);
    fs::write(
        manual_repo.join("bootstrap.sh"),
        "echo manual-bootstrap\necho manual > manual.txt\n",
    )
    .unwrap();
    let manual = run_lnk(&manual_repo, &["--no-emoji", "bootstrap"]);
    assert_success(&manual);
    assert_eq!(
        fs::read_to_string(manual_repo.join("manual.txt")).unwrap(),
        "manual\n"
    );
    assert!(combined_output(&manual).contains("manual-bootstrap"));
}

#[test]
fn output_global_options_smoke() {
    let root = TestDir::new("lnk-parity-output");
    let repo = root.join("repo");

    let color = command_output(&repo, &["--colors", "always", "init"], None);
    assert_success(&color);
    assert!(combined_output(&color).contains("\x1b["));

    let no_color = command_output(&repo, &["--colors", "never", "init"], None);
    assert_success(&no_color);
    assert!(!combined_output(&no_color).contains("\x1b["));

    let auto_no_color = command_output(&repo, &["init"], Some(("NO_COLOR", "1")));
    assert_success(&auto_no_color);
    assert!(!combined_output(&auto_no_color).contains("\x1b["));

    let emoji = command_output(&repo, &["--emoji", "init"], None);
    assert_success(&emoji);
    assert!(combined_output(&emoji).contains("💡"));

    let no_emoji = command_output(&repo, &["--no-emoji", "init"], None);
    assert_success(&no_emoji);
    assert!(!combined_output(&no_emoji).contains("💡"));

    let quiet = command_output(&repo, &["--quiet", "init"], None);
    assert_success(&quiet);
    assert!(combined_output(&quiet).is_empty());
}

#[test]
fn core_add_state_matches_frozen_parity_contract() {
    let root = TestDir::new("lnk-parity-add-contract");
    let repo = root.join("repo");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();

    assert_success(&run_lnk_with_home(&repo, &home, &["--no-emoji", "init"]));
    let vimrc = home.join(".vimrc");
    fs::write(&vimrc, "set number\n").unwrap();

    let add = run_lnk_with_home(&repo, &home, &["--no-emoji", "add", path(&vimrc)]);

    assert_success(&add);
    assert_eq!(
        git_stdout(&repo, &["log", "--format=%s", "-1"]).trim(),
        "lnk: added .vimrc"
    );
    assert_eq!(git_stdout(&repo, &["ls-files"]).trim(), ".lnk\n.vimrc");
    assert_eq!(fs::read_to_string(repo.join(".lnk")).unwrap(), ".vimrc\n");
    assert_eq!(
        fs::read_to_string(repo.join(".vimrc")).unwrap(),
        "set number\n"
    );
    assert_relative_symlink(&home.join(".vimrc"));
    assert!(symlink_target(&home.join(".vimrc")).ends_with("repo/.vimrc"));
    assert!(combined_output(&add).contains("Added .vimrc to lnk"));
}

#[test]
fn invalid_global_color_exits_nonzero_and_stays_quiet_when_requested() {
    let root = TestDir::new("lnk-parity-invalid-color");
    let repo = root.join("repo");

    let invalid = run_lnk(&repo, &["--colors", "sometimes", "init"]);
    assert_failure(&invalid);
    assert!(combined_output(&invalid).contains("invalid color mode"));

    let quiet_invalid = run_lnk(&repo, &["--quiet", "--colors", "sometimes", "init"]);
    assert_failure(&quiet_invalid);
    assert!(combined_output(&quiet_invalid).is_empty());
}

fn command_output(repo: &Path, args: &[&str], env: Option<(&str, &str)>) -> Output {
    let mut command = lnk_command(repo, args);
    if let Some((key, value)) = env {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn assert_relative_symlink(path: &Path) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(metadata.file_type().is_symlink());
    assert!(!fs::read_link(path).unwrap().is_absolute());
}

fn symlink_target(path: &Path) -> String {
    let link = fs::read_link(path).unwrap();
    let absolute = path.parent().unwrap().join(link);
    absolute.to_string_lossy().replace('\\', "/")
}
