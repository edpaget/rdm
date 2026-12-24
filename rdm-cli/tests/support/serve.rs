//! A running `rdm serve` over a [`Fixture`]'s plan repo, in the fixture's
//! sandbox, and raw HTTP/1.1 requests to it over [`std::net::TcpStream`]. The
//! server is killed when dropped.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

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
        let mut child = fx
            .sandbox
            .rdm()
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
            let mut line = String::new();
            while matches!(stderr.read_line(&mut line), Ok(read) if read > 0) {
                sink.lock().unwrap().push_str(&line);
                line.clear();
            }
        });
        Served {
            child,
            addr,
            stderr: log,
        }
    }

    /// Asks the server to shut down, as an operator's Ctrl-C or a service
    /// manager does.
    pub fn terminate(&self) {
        self.signal("-TERM");
    }

    /// Sends the server `signal`, as `kill` names it.
    pub fn signal(&self, signal: &str) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill").args([signal, &pid]).status();
        assert!(sent.unwrap().success());
    }

    /// Requires that the server ends by itself within `limit`, without a
    /// failure.
    pub fn ended(mut self, limit: Duration) {
        let asked = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(asked.elapsed() < limit, "still running: {}", self.stderr());
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(status.success(), "{status}: {}", self.stderr());
    }

    /// What the server has written to stderr so far.
    pub fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// The lines of [`stderr`](Served::stderr) that hold each of `parts`,
    /// once there is one: what the server writes before it answers may be read
    /// here after the answer.
    pub fn logged(&self, parts: &[&str]) -> Vec<String> {
        let asked = Instant::now();
        loop {
            let said = self.stderr();
            let lines = said
                .lines()
                .filter(|line| parts.iter().all(|part| line.contains(part)));
            let lines: Vec<String> = lines.map(str::to_string).collect();
            if !lines.is_empty() {
                return lines;
            }
            assert!(
                asked.elapsed() < Duration::from_secs(60),
                "{parts:?} was never logged: {said}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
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

    /// The page at `path` once it holds `what`, which the fixture running as
    /// `extension` puts there, asked again until it does: a fragment has 3 s,
    /// which a loaded machine may miss.
    pub fn page_with(&self, extension: &str, path: &str, what: &str) -> String {
        // This call has 60 s, so the executable starts within it.
        let started = self.post(&format!("/ops/{extension}.echo"), &json!({ "text": "up" }));
        assert_eq!(started.status, 200, "{}", started.body);
        let asked = Instant::now();
        loop {
            let page = self.get(path, "text/html");
            assert_eq!(page.status, 200, "{path}: {}", page.body);
            if page.body.contains(what) {
                return page.body;
            }
            assert!(
                asked.elapsed() < Duration::from_secs(60),
                "{path} never held `{what}`: {}\n{}",
                page.body,
                self.stderr()
            );
        }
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
