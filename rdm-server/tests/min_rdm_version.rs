//! `rdm-server` refuses to start on a plan repo whose `rdm.toml` requires a
//! newer rdm.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn server_refuses_repo_requiring_newer_rdm() {
    let root = tempfile::TempDir::new().unwrap();
    std::fs::write(
        root.path().join("rdm.toml"),
        "min_rdm_version = \"999.0.0\"\n",
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_rdm-server"))
        .env("RDM_ROOT", root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("rdm-server did not refuse the repo and kept running");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let stderr = std::io::read_to_string(child.stderr.take().unwrap()).unwrap();
    assert!(!status.success());
    assert!(stderr.contains("999.0.0"), "{stderr}");
}
