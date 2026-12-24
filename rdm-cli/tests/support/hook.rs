//! A fake authorization hook on `127.0.0.1`: it keeps what it is asked, and
//! answers what the test says. It ends when dropped.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

/// Well beyond what anything here takes, and less than a hung test may.
const PATIENCE: Duration = Duration::from_secs(60);

/// One question, as it arrived.
#[derive(Debug, Clone)]
pub struct Asked {
    /// The method and the path with its query.
    pub request: String,
    /// The headers, names lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Asked {
    /// The value of each header `name`.
    pub fn header(&self, name: &str) -> Vec<&str> {
        let values = self.headers.iter().filter(|(key, _)| key == name);
        values.map(|(_, value)| value.as_str()).collect()
    }

    /// The level asked for.
    pub fn level(&self) -> &str {
        self.body["level"].as_str().unwrap()
    }
}

/// What the hook does with a question.
pub enum Answer {
    /// Status `200` and this body.
    Json(Value),
    /// These bytes, then the end of the connection.
    Raw(String),
    /// Nothing until [`Hook::release`], then that the request is allowed.
    Hold,
    /// An answer that never ends, a byte at a time.
    Drip,
}

/// Status `200` and `body`.
pub fn ok(body: &str) -> String {
    response("200 OK", body)
}

/// `status`, with its reason, and `body`.
pub fn response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// That the request is allowed, and is `user`'s.
pub fn allow(user: &str) -> Answer {
    Answer::Json(json!({ "allow": true, "user": user }))
}

type Answers = dyn Fn(&Asked) -> Answer + Send + Sync;

struct State {
    answers: Box<Answers>,
    asked: Mutex<Vec<Asked>>,
    arrived: Condvar,
    released: Mutex<bool>,
    release: Condvar,
    ended: AtomicBool,
}

/// A running hook.
pub struct Hook {
    /// Its address, `127.0.0.1:<port>`.
    pub addr: String,
    state: Arc<State>,
}

impl Hook {
    /// A hook that answers each question as `answers` says, on a thread of its
    /// own.
    pub fn start(answers: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Hook {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let state = Arc::new(State {
            answers: Box::new(answers),
            asked: Mutex::default(),
            arrived: Condvar::new(),
            released: Mutex::default(),
            release: Condvar::new(),
            ended: AtomicBool::new(false),
        });
        let served = Arc::clone(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if served.ended.load(Ordering::SeqCst) {
                    return;
                }
                let state = Arc::clone(&served);
                std::thread::spawn(move || state.serve(stream.unwrap()));
            }
        });
        Hook { addr, state }
    }

    /// Its URL, whose path and query hold a secret of their own.
    pub fn url(&self) -> String {
        format!("http://{}/authorize?key=swordfish", self.addr)
    }

    /// What it was asked since this was last called.
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.state.asked.lock().unwrap())
    }

    /// Waits until it has been asked `count` questions.
    pub fn wait_for(&self, count: usize) {
        let asked = self.state.asked.lock().unwrap();
        let (asked, waited) = self
            .state
            .arrived
            .wait_timeout_while(asked, PATIENCE, |asked| asked.len() < count)
            .unwrap();
        assert!(!waited.timed_out(), "{} of {count}: {asked:?}", asked.len());
    }

    /// Answers the questions it [holds](Answer::Hold).
    pub fn release(&self) {
        *self.state.released.lock().unwrap() = true;
        self.state.release.notify_all();
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        self.state.ended.store(true, Ordering::SeqCst);
        self.release();
        // The listener looks at that when somebody connects.
        let _ = TcpStream::connect(&self.addr);
    }
}

impl State {
    fn serve(&self, mut stream: TcpStream) {
        let Some(asked) = read(&stream) else {
            return;
        };
        let answer = (self.answers)(&asked);
        self.asked.lock().unwrap().push(asked);
        self.arrived.notify_all();
        // The server may have given up, which is what some tests want.
        let _ = match answer {
            Answer::Json(body) => stream.write_all(ok(&body.to_string()).as_bytes()),
            Answer::Raw(raw) => stream.write_all(raw.as_bytes()),
            Answer::Hold => {
                let released = self.released.lock().unwrap();
                drop(self.release.wait_while(released, |released| !*released));
                stream.write_all(ok(r#"{"allow":true}"#).as_bytes())
            }
            Answer::Drip => self.drip(&mut stream),
        };
    }

    fn drip(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4000\r\n\r\n{")?;
        while !self.ended.load(Ordering::SeqCst) {
            stream.write_all(b" ")?;
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

/// The question on `stream`, or `None` when it ends before one.
fn read(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream);
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        match line.trim_end() {
            "" if lines.is_empty() => return None,
            "" => break,
            line => lines.push(line.to_string()),
        }
    }
    let request = lines.remove(0).trim_end_matches(" HTTP/1.1").to_string();
    let headers: Vec<(String, String)> = lines
        .iter()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length = headers.iter().find(|(name, _)| name == "content-length");
    let mut body = vec![0; length?.1.parse().ok()?];
    reader.read_exact(&mut body).ok()?;
    Some(Asked {
        request,
        headers,
        body: serde_json::from_slice(&body).unwrap(),
    })
}
