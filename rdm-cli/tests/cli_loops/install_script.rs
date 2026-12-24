//! The shipped `install.sh`, run offline against a published release's
//! generated installer: where `--dir` and the default put the binary, and what
//! a failed download does.
//!
//! `fixtures/rdm-cli-installer-v0.25.0.txt` is the `rdm-cli-installer.sh`
//! asset of rdm v0.25.0, as cargo-dist generated it, with its four
//! `_checksum_value`s emptied so that it accepts the archive built here. A real
//! installer is used because a stand-in would only repeat our own idea of the
//! options it takes.
//!
//! No network: the first `curl` on `PATH` is a stub that serves the two
//! release files from its own directory.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

use crate::sandbox::Sandbox;
use crate::workflow_support::repo_root;
use crate::{stderr, stdout};

const INSTALLER: &str = include_str!("fixtures/rdm-cli-installer-v0.25.0.txt");

/// What the released `rdm` prints.
const MARKER: &str = "rdm from the test release";

/// Fails as `curl -f` does on a 404 for a file that was not released.
const CURL: &str = r#"#!/bin/sh
out=/dev/stdout
while [ $# -gt 0 ]; do
    case "$1" in
        --proto) shift ;;
        -o) out="$2"; shift ;;
        -*) ;;
        *) url="$1" ;;
    esac
    shift
done
case "$url" in
    */rdm-cli-installer.sh) file=installer ;;
    *.tar.xz) file=archive ;;
    *) exit 22 ;;
esac
file="$(dirname "$0")/$file"
[ -f "$file" ] || exit 22
if [ "$out" = /dev/stdout ]; then cat "$file"; else cp "$file" "$out"; fi
"#;

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write script");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod script");
}

/// A machine to install on, whose `curl` reaches one release or none.
struct Machine {
    tmp: TempDir,
    sandbox: Sandbox,
}

impl Machine {
    /// `curl` finds nothing.
    fn without_release() -> Self {
        let tmp = TempDir::new().expect("temp dir");
        let sandbox = Sandbox::new(tmp.path()).expect("sandbox");
        let machine = Self { tmp, sandbox };
        std::fs::create_dir(machine.path("stub")).expect("stub dir");
        write_executable(&machine.path("stub/curl"), CURL);
        machine
    }

    /// `curl` finds the installer and, for every platform, an archive whose
    /// `rdm` prints [`MARKER`].
    fn with_release() -> Self {
        let machine = Self::without_release();
        std::fs::write(machine.path("stub/installer"), INSTALLER).expect("write installer");
        let package = machine.path("package/rdm-cli");
        std::fs::create_dir_all(&package).expect("package dir");
        write_executable(
            &package.join("rdm"),
            &format!("#!/bin/sh\necho '{MARKER}'\n"),
        );
        // Not compressed: both bsdtar and GNU tar go by the content.
        let out = Command::new("tar")
            .arg("cf")
            .arg(machine.path("stub/archive"))
            .arg("-C")
            .arg(machine.path("package"))
            .arg("rdm-cli/rdm")
            .output()
            .expect("spawn tar");
        assert!(out.status.success(), "tar failed: {}", stderr(&out));
        machine
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.tmp.path().join(relative)
    }

    /// `sh install.sh`, with no variable of the caller's but `PATH`.
    fn install(&self) -> Command {
        let mut path = self.path("stub").into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").expect("PATH is set"));
        let mut cmd = self.sandbox.cleared_command("sh");
        cmd.arg(repo_root().join("install.sh"))
            .env("PATH", path)
            .current_dir(self.tmp.path());
        cmd
    }

    /// Asserts that no shell profile was edited and no install receipt written.
    fn assert_user_files_untouched(&self) {
        for path in [".profile", ".bashrc", ".zshrc", ".config"] {
            let path = self.sandbox.home.join(path);
            assert!(!path.exists(), "{} was created", path.display());
        }
        let receipt = self.sandbox.xdg_config.join("rdm-cli");
        assert!(!receipt.exists(), "{} was created", receipt.display());
    }
}

fn run(cmd: &mut Command) -> Output {
    cmd.output().expect("spawn sh")
}

/// Asserts that the install succeeded and that `rdm` is the released binary.
fn assert_installed(out: &Output, rdm: &Path) {
    assert!(
        out.status.success(),
        "install.sh exited with {}\nstdout: {}\nstderr: {}",
        out.status,
        stdout(out),
        stderr(out)
    );
    let ran = Command::new(rdm)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}\n{}", rdm.display(), stdout(out)));
    assert_eq!(stdout(&ran).trim(), MARKER);
}

#[test]
fn dir_puts_the_binary_in_the_named_directory() {
    let machine = Machine::with_release();
    let dir = machine.path("my tools/bin");
    let others = [machine.path("app-dir"), machine.path("dist-dir")];

    let out = run(machine
        .install()
        .arg("--dir")
        .arg(&dir)
        .env("RDM_CLI_INSTALL_DIR", &others[0])
        .env("CARGO_DIST_FORCE_INSTALL_DIR", &others[1]));

    assert_installed(&out, &dir.join("rdm"));
    for other in others.iter().chain([&machine.sandbox.home.join(".cargo")]) {
        assert!(!other.exists(), "{} was created", other.display());
    }
    machine.assert_user_files_untouched();
}

/// The generated installer uses `<dir>/bin` for a directory that is the Cargo
/// home; `--dir` names the directory itself there too.
#[test]
fn dir_may_be_the_cargo_home() {
    let machine = Machine::with_release();

    let default_home = machine.sandbox.home.join(".cargo");
    let out = run(machine.install().arg("--dir").arg(&default_home));
    assert_installed(&out, &default_home.join("rdm"));

    let set_home = machine.path("cargo-home");
    let out = run(machine
        .install()
        .arg("--dir")
        .arg(&set_home)
        .env("CARGO_HOME", &set_home));
    assert_installed(&out, &set_home.join("rdm"));

    for home in [default_home, set_home] {
        assert!(!home.join("bin").exists(), "{}/bin exists", home.display());
    }
    machine.assert_user_files_untouched();
}

#[test]
fn without_dir_the_binary_goes_to_cargo_home() {
    let machine = Machine::with_release();
    let out = run(&mut machine.install());
    assert_installed(&out, &machine.sandbox.home.join(".cargo/bin/rdm"));
}

#[test]
fn dir_fails_when_the_installer_cannot_be_downloaded() {
    let machine = Machine::without_release();
    let dir = machine.path("bin");
    let out = run(machine.install().arg("--dir").arg(&dir));
    assert!(!out.status.success(), "stdout: {}", stdout(&out));
    assert!(!dir.join("rdm").exists());
}
