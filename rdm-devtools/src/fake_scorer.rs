//! A stand-in for Ollama, for tests: a server on this machine that answers
//! `POST /api/show`, `GET /api/tags`, `GET /api/ps`, `POST /api/generate` and
//! `POST /v1/systemone`, and keeps every request it got.
//!
//! What it answers to a text is a function of the text, given by the test. The
//! text is a general model's prompt, or what a decision model is asked about.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use serde_json::{Value, json};

/// The model a [`FakeScorer`] has.
#[derive(Debug, Clone)]
pub struct FakeModel {
    /// Its name.
    pub name: String,
    /// The digest of its weights.
    pub digest: String,
    /// The memory it takes once it is loaded, in bytes.
    pub size: u64,
    /// What it can do; one with `thinking` can be told not to.
    pub capabilities: Vec<String>,
    /// What it runs on.
    pub runner: String,
    /// The host `/api/show` says it runs on, if that is another.
    pub remote_in_show: Option<String>,
    /// The same in `/api/tags`.
    pub remote_in_tags: Option<String>,
    /// Another model that is loaded already.
    pub other_loaded: Option<String>,
}

impl FakeModel {
    /// A general model that runs on this machine.
    #[must_use]
    pub fn local(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            digest: format!("digest-of-{name}"),
            size: 5_000_000_000,
            capabilities: vec!["completion".to_owned()],
            runner: "llamacpp".to_owned(),
            remote_in_show: None,
            remote_in_tags: None,
            other_loaded: None,
        }
    }

    /// A decision model that runs on this machine.
    #[must_use]
    pub fn decides(name: &str) -> Self {
        Self {
            capabilities: vec!["decision".to_owned()],
            ..Self::local(name)
        }
    }

    /// Whether it answers `/v1/systemone`, and not `/api/generate`.
    #[must_use]
    pub fn is_decision(&self) -> bool {
        self.capabilities.iter().any(|c| c == "decision")
    }
}

/// The answer to a text.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// These five scores from 1 to 5, in the order in which they are asked
    /// for. A decision model's levels count from 0, so it answers one less.
    Scores([f64; 5]),
    /// This text from a general model.
    Text(String),
    /// These scores, from a general model that runs on this host.
    Remote(String, [f64; 5]),
    /// The refusal of a text with more tokens than the context.
    TooLong,
    /// This status, with a reason.
    Status(u16, String),
    /// A redirect to this address.
    Redirect(String),
    /// The connection is closed without an answer.
    HangUp,
}

/// A request a [`FakeScorer`] got.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// Its path, such as `/api/show`.
    pub path: String,
    /// Its body; `null` when it had none.
    pub body: Value,
}

impl Request {
    /// The text it holds, in `prompt` or in `state`; `None` when it has none,
    /// or an empty one.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        let held = |field: &str| self.body[field].as_str().filter(|t| !t.is_empty());
        held("prompt").or_else(|| held("state"))
    }

    /// Whether it asks to take the model out of memory.
    #[must_use]
    pub fn unloads(&self) -> bool {
        self.path == "/api/generate" && self.body["keep_alive"] == 0
    }
}

struct State {
    model: FakeModel,
    answer: Box<dyn Fn(&str) -> Reply + Send + Sync>,
    loaded: AtomicBool,
    stopping: AtomicBool,
    requests: Mutex<Vec<Request>>,
}

/// The server. It stops when it is dropped.
pub struct FakeScorer {
    address: SocketAddr,
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for FakeScorer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeScorer")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl FakeScorer {
    /// Starts a server that has `model` and answers each text by `answer`.
    ///
    /// # Panics
    ///
    /// When no port of this machine can be listened on.
    #[must_use]
    pub fn start(model: FakeModel, answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port of this machine");
        let address = listener.local_addr().expect("a bound listener's address");
        let state = Arc::new(State {
            model,
            answer: Box::new(answer),
            loaded: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            requests: Mutex::default(),
        });
        let theirs = Arc::clone(&state);
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if theirs.stopping.load(Ordering::SeqCst) {
                    return;
                }
                let state = Arc::clone(&theirs);
                // Its own thread, because the memory is asked for while a
                // prompt is answered. A client that goes away is no failure.
                std::thread::spawn(move || drop(state.serve(stream)));
            }
        });
        Self {
            address,
            state,
            thread: Some(thread),
        }
    }

    /// Its address, such as `http://127.0.0.1:50000`.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    /// The requests so far, without those for the memory, which come at any
    /// time.
    #[must_use]
    pub fn requests(&self) -> Vec<Request> {
        let of = |r: &&Request| r.path != "/api/ps";
        self.state.recorded().iter().filter(of).cloned().collect()
    }

    /// The texts so far, of either form.
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        let requests = self.requests();
        let texts = requests.iter().filter_map(Request::text);
        texts.map(str::to_owned).collect()
    }

    /// Whether the model is in memory.
    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.state.loaded.load(Ordering::SeqCst)
    }
}

impl Drop for FakeScorer {
    fn drop(&mut self) {
        self.state.stopping.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for a connection.
        drop(TcpStream::connect(self.address));
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

impl State {
    fn recorded(&self) -> MutexGuard<'_, Vec<Request>> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self, stream: TcpStream) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
        let mut length = 0;
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        let request = Request {
            path,
            body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        };
        self.recorded().push(request.clone());
        let (status, location, answer) = match self.answer(&request) {
            Some(answer) => answer,
            None => return Ok(()),
        };
        let answer = answer.to_string();
        let location = location.map_or_else(String::new, |to| format!("Location: {to}\r\n"));
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 {status} Fake\r\nContent-Type: application/json\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        )
    }

    /// The status, where a redirect leads, and the body; `None` to hang up.
    fn answer(&self, request: &Request) -> Option<(u16, Option<String>, Value)> {
        let model = &self.model;
        let asked = request.body["model"].as_str().unwrap_or_default();
        // A name without a tag means the tag `latest`.
        let ours = model.name == asked || model.name == format!("{asked}:latest");
        let missing = json!({"error": format!("model '{asked}' not found")});
        Some(match request.path.as_str() {
            "/api/show" if ours => {
                let mut shown = json!({
                    "capabilities": model.capabilities,
                    "details": {"quantization_level": "Q4_K_M", "runner": model.runner},
                });
                if let Some(host) = &model.remote_in_show {
                    shown["remote_host"] = json!(host);
                }
                (200, None, shown)
            }
            "/api/tags" => {
                let mut tag = json!({"name": model.name, "digest": model.digest});
                if let Some(host) = &model.remote_in_tags {
                    tag["remote_host"] = json!(host);
                }
                (
                    200,
                    None,
                    json!({"models": [{"name": "another:1b", "digest": "x"}, tag]}),
                )
            }
            "/api/ps" => {
                let ours = self.loaded.load(Ordering::SeqCst).then_some(&model.name);
                let models: Vec<Value> = ours
                    .into_iter()
                    .chain(&model.other_loaded)
                    .map(|name| json!({"name": name, "size": model.size}))
                    .collect();
                (200, None, json!({"models": models}))
            }
            "/v1/systemone" if ours && !model.is_decision() => (
                400,
                None,
                json!({"error": format!("model {:?} is not a llama.cpp decision model", model.name)}),
            ),
            "/api/generate" | "/v1/systemone" if ours => match request.text() {
                None => {
                    self.loaded.store(!request.unloads(), Ordering::SeqCst);
                    (200, None, json!({"response": "", "done": true}))
                }
                Some(text) => {
                    self.loaded.store(true, Ordering::SeqCst);
                    self.reply(text, request.path == "/v1/systemone")?
                }
            },
            _ => (404, None, missing),
        })
    }

    fn reply(&self, text: &str, decides: bool) -> Option<(u16, Option<String>, Value)> {
        let said = |answer: String| {
            json!({
                "response": answer,
                "done": true,
                "prompt_eval_count": text.len() / 4,
                "eval_count": 45,
            })
        };
        let of = |scores: [f64; 5]| {
            let names = ["ambiguity", "subtlety", "verification", "coupling", "size"];
            let by_name = |value: &dyn Fn(f64) -> Value| -> Value {
                let fields = names.into_iter().zip(scores);
                Value::Object(fields.map(|(n, s)| (n.to_owned(), value(s))).collect())
            };
            if decides {
                return json!({
                    "answers": by_name(&|s| json!({"type": "score", "score": s - 1.0})),
                    "usage": {"input_tokens": text.len() / 4, "output_tokens": 0},
                });
            }
            said(by_name(&|s| json!(s)).to_string())
        };
        Some(match (self.answer)(text) {
            Reply::Scores(scores) => (200, None, of(scores)),
            Reply::Text(text) => (200, None, said(text)),
            Reply::Remote(host, scores) => {
                let mut answer = of(scores);
                answer["remote_host"] = json!(host);
                (200, None, answer)
            }
            Reply::TooLong => (
                400,
                None,
                json!({"error": "request (28030 tokens) exceeds the available context size (16384 tokens), try increasing it"}),
            ),
            Reply::Status(status, why) => (status, None, json!({"error": why})),
            Reply::Redirect(to) => (307, Some(to), Value::Null),
            Reply::HangUp => return None,
        })
    }
}
