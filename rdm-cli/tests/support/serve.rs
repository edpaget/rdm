//! A running `rdm serve` over a [`Fixture`]'s plan repo, isolated as the
//! fixture's `rdm` is, and raw HTTP/1.1 requests to it over
//! [`std::net::TcpStream`]. The server is killed when dropped.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::ext_fixture::Fixture;

/// A running `rdm serve`.
pub struct Served {
    child: Child,
    /// The address it listens on, `127.0.0.1:<port>`.
    pub addr: String,
    stderr: Arc<Mutex<String>>,
}

/// One response: its status, headers (names lowercased) and body.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    /// The value of header `name`, if any.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body, parsed as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|err| panic!("{err}: {}", self.body))
    }
}

impl Served {
    /// Starts `rdm serve --port 0 <args>` over `fx`'s plan repo and waits
    /// until it listens.
    pub fn start(fx: &Fixture, args: &[&str]) -> Served {
        Served::start_with_env(fx, args, &[])
    }

    /// [`start`](Served::start) with the environment variables `env`.
    pub fn start_with_env(fx: &Fixture, args: &[&str], env: &[(&str, &str)]) -> Served {
        let mut child = Command::new(assert_cmd::cargo::cargo_bin("rdm"))
            .env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env_remove("RDM_SESSION")
            .env_remove("RDM_SERVER_AUTOCOMMIT")
            .env_remove("RDM_SERVER_QUICK_FILTERS")
            .env_remove("RDM_SERVER_ALLOWED_HOSTS")
            .env("HOME", fx.dir("home"))
            .env("XDG_CONFIG_HOME", fx.dir("config"))
            .env("XDG_CACHE_HOME", fx.dir("cache"))
            .env("XDG_DATA_HOME", fx.dir("data"))
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@test.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@test.com")
            .envs(env.iter().copied())
            .arg("--root")
            .arg(fx.root.path())
            .args(["serve", "--port", "0"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let mut boot = String::new();
        let addr = loop {
            let mut line = String::new();
            if stderr.read_line(&mut line).unwrap() == 0 {
                let _ = child.kill();
                let _ = child.wait();
                panic!("rdm serve exited before listening:\n{boot}");
            }
            boot.push_str(&line);
            if let Some(addr) = line.trim().strip_prefix("rdm serve listening on http://") {
                break addr.to_string();
            }
        };
        // Keep draining stderr, so a server that warns on every mutation
        // never blocks on a full pipe.
        let log = Arc::new(Mutex::new(boot));
        let sink = Arc::clone(&log);
        std::thread::spawn(move || {
            let mut rest = String::new();
            let _ = stderr.read_to_string(&mut rest);
            sink.lock().unwrap().push_str(&rest);
        });
        Served {
            child,
            addr,
            stderr: log,
        }
    }

    /// What the server has written to stderr so far.
    pub fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// Sends `method path` with `headers` and `body`, and reads the whole
    /// response.
    pub fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Response {
        let mut stream = TcpStream::connect(&self.addr).unwrap();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.addr,
            body.len()
        );
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        parse(&raw)
    }

    /// `POST path` with `input` as its JSON body.
    pub fn post(&self, path: &str, input: &Value) -> Response {
        self.request(
            "POST",
            path,
            &[("Content-Type", "application/json")],
            &input.to_string(),
        )
    }

    /// `GET path` accepting `accept`.
    pub fn get(&self, path: &str, accept: &str) -> Response {
        self.request("GET", path, &[("Accept", accept)], "")
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A raw HTTP/1.1 response, its body as given or de-chunked.
fn parse(raw: &str) -> Response {
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line: {raw}"));
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let chunked = headers
        .iter()
        .any(|(name, value)| name == "transfer-encoding" && value.contains("chunked"));
    let body = if chunked {
        dechunk(body)
    } else {
        body.to_string()
    };
    Response {
        status,
        headers,
        body,
    }
}

/// A chunked body's content.
fn dechunk(mut body: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = body.split_once("\r\n") {
        let Ok(size) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        if size == 0 {
            break;
        }
        out.push_str(&rest[..size]);
        body = rest[size..].trim_start_matches("\r\n");
    }
    out
}
