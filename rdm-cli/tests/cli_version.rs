//! `rdm --version` / `rdm -V` print the crate version and need no plan repo.

use assert_cmd::Command;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

fn rdm_in_bare_dir(dir: &TempDir) -> Command {
    let mut cmd = sandbox::rdm();
    cmd.current_dir(dir.path());

    cmd
}

#[test]
fn version_flags_print_crate_version_without_a_plan_repo() {
    let dir = TempDir::new().unwrap();
    let expected = format!("rdm {}\n", env!("CARGO_PKG_VERSION"));

    for flag in ["--version", "-V"] {
        rdm_in_bare_dir(&dir)
            .arg(flag)
            .assert()
            .success()
            .stdout(expected.clone());
    }
}
