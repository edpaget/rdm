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

/// A running `rdm serve` over a new plan repo.
#[cfg(any(feature = "git", not(feature = "ext-web")))]
struct Serving {
    _root: tempfile::TempDir,
    child: std::process::Child,
    addr: String,
    /// What it said on stderr before it listened.
    boot: String,
}

#[cfg(any(feature = "git", not(feature = "ext-web")))]
impl Serving {
    /// Starts `rdm serve` with `args` and `env`, and waits until it listens.
    fn start(args: &[&str], env: &[(&str, &str)]) -> Serving {
        use std::io::{BufRead, BufReader};

        let root = tempfile::TempDir::new().unwrap();
        rdm()
            .arg("--root")
            .arg(root.path())
            .arg("init")
            .assert()
            .success();
        let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("rdm"))
            .arg("--root")
            .arg(root.path())
            .args(["serve", "--port", "0"])
            .args(args)
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .envs(env.iter().copied())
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
        Serving {
            _root: root,
            child,
            addr,
            boot,
        }
    }

    /// The whole response to `GET path`.
    fn get(&self, path: &str) -> String {
        self.get_from(path, &self.addr)
    }

    /// The whole response to `GET path` with `Host: host`.
    fn get_from(&self, path: &str, host: &str) -> String {
        use std::io::{Read, Write};

        let mut stream = std::net::TcpStream::connect(&self.addr).unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }
}

#[cfg(any(feature = "git", not(feature = "ext-web")))]
impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `rdm serve` resolves its changeset at startup and advertises it on every
/// response as `X-Rdm-Changeset` — the changeset `POST /ops/repo.commit`
/// lands. Only a `git` build resolves one.
#[cfg(feature = "git")]
#[test]
fn serve_advertises_its_changeset() {
    let served = Serving::start(&[], &[("RDM_SESSION", "serve-cs")]);
    let response = served.get("/healthz");
    assert!(
        response
            .lines()
            .any(|line| line.eq_ignore_ascii_case("x-rdm-changeset: serve-cs")),
        "{response}"
    );
    assert!(
        served.boot.contains("serve-cs"),
        "the boot warning names it: {}",
        served.boot
    );
}

/// A host given by the flag, or by the variable, is answered for beside the
/// loopback ones, and no other is.
#[cfg(any(feature = "git", not(feature = "ext-web")))]
#[test]
fn serve_answers_an_allowed_host() {
    for (args, env) in [
        (&["--allowed-host", "rdm.example"][..], &[][..]),
        (&[], &[("RDM_SERVER_ALLOWED_HOSTS", "rdm.example")]),
    ] {
        let served = Serving::start(args, env);
        for (host, status) in [
            (served.addr.as_str(), "200"),
            ("rdm.example", "200"),
            ("evil.example", "403"),
        ] {
            let response = served.get_from("/healthz", host);
            let answered = response.split(' ').nth(1);
            assert_eq!(answered, Some(status), "{host}: {response}");
        }
    }
}

/// `rdm serve` exits non-zero naming an allowed host that is no plain
/// hostname, before it listens.
#[test]
fn serve_refuses_an_allowed_host_that_is_no_plain_hostname() {
    let dir = tempfile::TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    for (args, env) in [
        (&["--allowed-host", "rdm.example:8443"][..], ""),
        (&[], "rdm.example:8443"),
    ] {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(["serve", "--port", "0"])
            .args(args)
            .env("RDM_SERVER_ALLOWED_HOSTS", env)
            .timeout(std::time::Duration::from_secs(60))
            .assert()
            .failure()
            .stderr(predicate::str::contains("rdm.example:8443"))
            .stderr(predicate::str::contains("listening").not());
    }
}

/// A build without the web extension answers the operations, the generic
/// document pages and the health check, and nothing where the project pages
/// would be; a quick filter is accepted, with a warning that no page shows
/// it.
#[cfg(not(feature = "ext-web"))]
#[test]
fn serve_without_web_serves_the_generic_routes_only() {
    let served = Serving::start(&["--quick-filter", "Bugs:bug"], &[]);
    let warned = served
        .boot
        .lines()
        .filter(|line| line.starts_with("WARN: ") && line.contains("web extension"));
    assert_eq!(warned.count(), 1, "{}", served.boot);
    for (path, status) in [
        ("/healthz", "200"),
        ("/ops", "200"),
        ("/projects/p/docs", "200"),
        ("/", "404"),
        ("/projects", "404"),
        ("/projects/p/tasks", "404"),
        ("/static/styles.css", "404"),
    ] {
        let response = served.get(path);
        let answered = response.split(' ').nth(1);
        assert_eq!(answered, Some(status), "{path}: {response}");
    }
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
