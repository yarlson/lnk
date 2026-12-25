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
head=""
while [ $# -gt 0 ]; do
    case "$1" in
        -o) out="$2"; shift 2 ;;
        -*I) head=1; shift ;;
        -*) shift ;;
        *) url="$1"; shift ;;
    esac
done
if [ -n "$head" ]; then
    [ -f "$RELEASE/headers" ] || exit 22
    cat "$RELEASE/headers"
    exit 0
fi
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

    fn hash(&self, platform: &str) -> String {
        let output = Command::new("shasum")
            .args(["-a", "256"])
            .arg(self.path("release").join(archive_name(platform)))
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()[..64].to_owned()
    }

    fn checksums(&self, platform: &str, hash: Option<&str>) {
        let name = archive_name(platform);
        let hash = hash.map_or_else(|| self.hash(platform), str::to_owned);
        write(
            &self.path("release/checksums.txt"),
            &format!("{hash}  {name}\n"),
        );
    }

    fn install(&self) -> Output {
        self.installer()
            .env("LNK_VERSION", "v9.9.9")
            .output()
            .unwrap()
    }

    /// Lets the script find the version, from `headers` as the answer of GitHub.
    fn install_latest(&self, headers: Option<&str>) -> Output {
        if let Some(headers) = headers {
            write(&self.path("release/headers"), headers);
        }
        self.installer().output().unwrap()
    }

    fn installer(&self) -> Command {
        let path = format!(
            "{}:{}",
            self.path("tools").display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = Command::new("bash");
        command
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh"))
            .env("PATH", path)
            .env("RELEASE", self.path("release"))
            .env("INSTALL_DIR", self.path("bin"))
            .env_remove("LNK_VERSION");
        command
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
    release.checksums("Linux_x86_64", None);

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
    release.checksums("Windows_x86_64", None);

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

#[test]
fn refuses_an_archive_that_cannot_be_verified() {
    for (checksums, message) in [
        (None, "Could not download checksums.txt"),
        (
            Some("0000  lnk_Darwin_arm64.tar.gz\n"),
            "checksums.txt has no entry for lnk_Linux_x86_64.tar.gz",
        ),
    ] {
        let release = Release::new("Linux_x86_64", "lnk", WORKING);
        release.uname("Linux", "x86_64");
        if let Some(content) = checksums {
            write(&release.path("release/checksums.txt"), content);
        }

        let output = release.install();

        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{stderr}");
        assert!(!release.path("bin").exists());
        assert!(!release.path("tmp").exists(), "temporary directory left");
    }
}

#[test]
fn reads_checksums_with_crlf_and_binary_markers() {
    let release = Release::new("Linux_x86_64", "lnk", WORKING);
    release.uname("Linux", "x86_64");
    let hash = release.hash("Linux_x86_64");
    write(
        &release.path("release/checksums.txt"),
        &format!("0000 *lnk_Darwin_arm64.tar.gz\r\n{hash} *lnk_Linux_x86_64.tar.gz\r\n"),
    );

    let output = release.install();

    assert!(output.status.success(), "{}", combined_output(&output));
    assert!(release.path("bin/lnk").is_file());
}

#[test]
fn takes_the_latest_version_from_the_redirect_or_falls_back() {
    let releases = "https://github.com/yarlson/lnk/releases";
    let redirect = format!("HTTP/2 302\r\nlocation: {releases}/tag/v1.2.3\r\n\r\n");
    let no_release = format!("HTTP/2 302\r\nLocation: {releases}\r\n\r\n");
    for (headers, version) in [
        (Some(redirect.as_str()), "v1.2.3"),
        (Some(&no_release), "v0.10.0"),
        (None, "v0.10.0"),
    ] {
        let release = Release::new("Linux_x86_64", "lnk", WORKING);
        release.uname("Linux", "x86_64");
        release.checksums("Linux_x86_64", None);

        let output = release.install_latest(headers);

        let text = combined_output(&output);
        assert!(output.status.success(), "{text}");
        assert!(
            text.contains(&format!("/releases/download/{version}/lnk_Linux")),
            "{headers:?}: {text}"
        );
    }
}
