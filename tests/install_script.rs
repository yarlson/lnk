//! `install.sh` against a local release, with `curl`, `sudo` and `uname` replaced.
#![cfg(unix)]
mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use common::{TestDir, combined_output, set_mode};

const CURL: &str = r#"#!/bin/sh
out=""
url=""
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out="$2"; shift 2 ;;
        -*) shift ;;
        *) url="$1"; shift ;;
    esac
done
file="$RELEASE/$(basename "$url")"
[ -f "$file" ] || exit 22
cp "$file" "$out"
"#;

struct Release {
    root: TestDir,
}

impl Release {
    /// A release for `platform` that holds `script` under the name `binary`.
    fn new(platform: &str, binary: &str, script: &str) -> Self {
        let release = Self {
            root: TestDir::new("lnk-install"),
        };
        let content = release.root.join("content");
        write(&content.join(binary), script);
        set_mode(&content.join(binary), 0o755);
        fs::create_dir_all(release.path("release")).unwrap();
        let archive = release.path("release").join(archive_name(platform));
        let status = Command::new("tar")
            .args(["-czf", archive.to_str().unwrap(), "-C"])
            .arg(&content)
            .arg(binary)
            .status()
            .unwrap();
        assert!(status.success());

        release.tool("curl", CURL);
        release.tool("sudo", "#!/bin/sh\necho \"sudo $*\" >&2\nexit 1\n");
        release.tool(
            "mktemp",
            "#!/bin/sh\nmkdir \"$RELEASE/../tmp\" && echo \"$RELEASE/../tmp\"\n",
        );
        release
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn tool(&self, name: &str, script: &str) {
        let path = self.path("tools").join(name);
        write(&path, script);
        set_mode(&path, 0o755);
    }

    fn uname(&self, system: &str, machine: &str) {
        self.tool(
            "uname",
            &format!("#!/bin/sh\n[ \"$1\" = -s ] && echo {system} || echo {machine}\n"),
        );
    }

    fn checksums(&self, platform: &str, hash: Option<&str>) {
        let name = archive_name(platform);
        let hash = hash.map(str::to_owned).unwrap_or_else(|| {
            let output = Command::new("shasum")
                .args(["-a", "256"])
                .arg(self.path("release").join(&name))
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap()[..64].to_owned()
        });
        write(
            &self.path("release/checksums.txt"),
            &format!("{hash}  {name}\n"),
        );
    }

    fn install(&self) -> Output {
        let path = format!(
            "{}:{}",
            self.path("tools").display(),
            std::env::var("PATH").unwrap()
        );
        Command::new("bash")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh"))
            .env("PATH", path)
            .env("RELEASE", self.path("release"))
            .env("INSTALL_DIR", self.path("bin"))
            .env("LNK_VERSION", "v9.9.9")
            .output()
            .unwrap()
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn archive_name(platform: &str) -> String {
    format!("lnk_{platform}.tar.gz")
}

const WORKING: &str = "#!/bin/sh\necho lnk 9.9.9\n";

#[test]
fn installs_a_verified_binary_into_a_writable_directory_without_sudo() {
    let release = Release::new("Linux_x86_64", "lnk", WORKING);
    release.uname("Linux", "x86_64");
    release.checksums("Linux_x86_64", None);

    let output = release.install();

    let text = combined_output(&output);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("Installed version: lnk 9.9.9"), "{text}");
    assert!(
        !text.contains("sudo") && !text.contains("skipping"),
        "{text}"
    );
    assert!(release.path("bin/lnk").is_file());
    assert!(!release.path("tmp").exists(), "temporary directory left");
}

#[test]
fn refuses_an_archive_with_the_wrong_checksum() {
    let release = Release::new("Linux_x86_64", "lnk", WORKING);
    release.uname("Linux", "x86_64");
    release.checksums("Linux_x86_64", Some(&"0".repeat(64)));

    let output = release.install();

    let text = combined_output(&output);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("Checksum mismatch"), "{text}");
    assert!(!release.path("bin/lnk").exists());
    assert!(!release.path("tmp").exists(), "temporary directory left");
}

#[test]
fn does_not_report_success_for_a_binary_that_cannot_run() {
    let release = Release::new("Linux_x86_64", "lnk", "#!/bin/sh\nexit 126\n");
    release.uname("Linux", "x86_64");

    let output = release.install();

    let text = combined_output(&output);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("cannot run"), "{text}");
    assert!(!text.contains("installed successfully"), "{text}");
}

#[test]
fn keeps_the_exe_name_on_windows() {
    let release = Release::new("Windows_x86_64", "lnk.exe", WORKING);
    release.uname("MINGW64_NT-10.0", "x86_64");

    let output = release.install();

    assert!(output.status.success(), "{}", combined_output(&output));
    assert!(release.path("bin/lnk.exe").is_file());
}

#[test]
fn rejects_windows_arm64_on_stderr() {
    let release = Release::new("Windows_arm64", "lnk.exe", WORKING);
    release.uname("MINGW64_NT-10.0", "aarch64");

    let output = release.install();

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Windows arm64 is not supported"));
    assert!(!release.path("bin").exists());
}
