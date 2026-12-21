use assert_cmd::Command;
use predicates::prelude::*;

fn rdm() -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent");
    cmd
}

#[test]
fn serve_help_mentions_port_and_bind() {
    rdm()
        .arg("serve")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("--port"))
        .stdout(predicate::str::contains("--bind"));
}

#[test]
fn help_includes_serve_command() {
    rdm()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("serve"));
}

/// `rdm serve` resolves its changeset at startup and advertises it on every
/// response as `X-Rdm-Changeset` — the changeset `POST /ops/repo.commit`
/// lands. Only a `git` build resolves one.
#[cfg(feature = "git")]
#[test]
fn serve_advertises_its_changeset() {
    use std::io::{BufRead, BufReader, Read, Write};

    let dir = tempfile::TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();

    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("rdm"))
        .arg("--root")
        .arg(dir.path())
        .args(["serve", "--port", "0"])
        .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .env("RDM_SESSION", "serve-cs")
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut boot = String::new();
    let addr = loop {
        let mut line = String::new();
        if stderr.read_line(&mut line).unwrap() == 0 {
            let _ = child.kill();
            panic!("rdm serve exited before listening:\n{boot}");
        }
        boot.push_str(&line);
        if let Some(addr) = line.trim().strip_prefix("rdm serve listening on http://") {
            break addr.to_string();
        }
    };

    let response = (|| -> std::io::Result<String> {
        let mut stream = std::net::TcpStream::connect(&addr)?;
        write!(
            stream,
            "GET /healthz HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
        )?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        Ok(response)
    })();
    let _ = child.kill();
    let _ = child.wait();
    let response = response.unwrap();

    assert!(
        response
            .lines()
            .any(|line| line.eq_ignore_ascii_case("x-rdm-changeset: serve-cs")),
        "{response}"
    );
    assert!(
        boot.contains("serve-cs"),
        "the boot warning names it: {boot}"
    );
}

/// `rdm serve` on a plan repo whose `rdm.toml` requires an extension this
/// machine does not provide exits non-zero naming it, before it listens.
#[test]
fn serve_refuses_a_repo_requiring_an_absent_extension() {
    let dir = tempfile::TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    let config = dir.path().join("rdm.toml");
    let mut toml = std::fs::read_to_string(&config).unwrap();
    toml.push_str("\n[extensions.required]\nnope = \"^1\"\n");
    std::fs::write(&config, toml).unwrap();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["serve", "--port", "0"])
        .timeout(std::time::Duration::from_secs(60))
        .assert()
        .failure()
        .stderr(predicate::str::contains("nope"))
        .stderr(predicate::str::contains("listening").not());
}
