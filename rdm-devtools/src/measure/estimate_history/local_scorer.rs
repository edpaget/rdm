//! Asks a model that Ollama serves on this machine for the scores of a text.
//!
//! The text is somebody's plan, so it must not leave the machine. The server's
//! address has to be a loopback one, and the client goes nowhere else
//! ([`rdm_server::loopback`]). Ollama can also pass a prompt on to a model that
//! runs remotely, so a model is refused when its name or the server says it is
//! such a one, before any text is sent. A server that forwarded text and did
//! not say so would go unnoticed.
//!
//! Models are asked in different ways. What differs is a [`RequestForm`], and
//! nothing here knows which there are.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};

use rdm_server::loopback::{self, InvalidAddress};
use reqwest::{Client, StatusCode, Url, header};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::runtime::Runtime;

use super::formula::{ScorerId, Scores};
use super::scorer::{Input, limits};
use crate::measure::refuter_agreement::corpus::sha256;

/// How long one request may take, loading the model included.
pub const TIMEOUT: Duration = Duration::from_secs(600);

/// How a kind of model is asked.
pub trait RequestForm: fmt::Debug + Send + Sync {
    /// The path of the request, without a slash before it.
    fn path(&self) -> &'static str;

    /// Everything that is asked about `input`, with at most `limit` characters
    /// of it. Its hash is the prompt's.
    fn prompt(&self, input: &Input<'_>, limit: usize) -> String;

    /// The request's body, with a [`prompt`](Self::prompt).
    fn body(&self, model: &str, prompt: &str) -> String;

    /// What the body says beside the model and the prompt, as a text that is
    /// the same whenever that is.
    fn settings(&self) -> String;

    /// The context it asks for, in tokens; `None` when that is not up to the
    /// request.
    fn num_ctx(&self) -> Option<u32>;

    /// The seed it asks for; `None` when that is not up to the request.
    fn seed(&self) -> Option<u64>;

    /// Whether this refusal says that the text is too long.
    fn too_long(&self, status: u16, message: &str) -> bool;

    /// Reads the body of an answer of status `200`.
    ///
    /// # Errors
    ///
    /// [`NoAnswer::Remote`] when it says that a remote model gave it,
    /// [`NoAnswer::NotUnderstood`] when it is not what the server sends, and
    /// [`NoAnswer::NoScores`] when a score is missing or out of range.
    fn read(&self, answer: &[u8]) -> Result<Answer, NoAnswer>;

    /// Whether a model on this `runner` has to be unloaded after every answer.
    fn unload_after_answer(&self, runner: &str) -> bool;

    /// The hash of the prompt of each target without an item in it, by the
    /// target's name.
    fn prompt_hashes(&self) -> BTreeMap<String, String> {
        let hash = |input: Input<'_>| {
            let prompt = self.prompt(&input, usize::MAX);
            (input.target().to_owned(), sha256(&prompt))
        };
        Input::empty().map(hash).into()
    }

    /// The hash of everything beside the prompt that settles the answers of
    /// `model`, whose weights have this `digest`, to inputs of at most
    /// `max_input_chars`.
    fn definition_sha256(&self, model: &str, digest: &str, max_input_chars: usize) -> String {
        let path = self.path();
        let settings = self.settings();
        sha256(&format!(
            "{path}\0{model}\0{digest}\0{max_input_chars}\0{settings}"
        ))
    }
}

/// What a model answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The scores.
    pub scores: Scores,
    /// The tokens it read.
    pub input_tokens: u64,
    /// The tokens it wrote.
    pub output_tokens: u64,
}

/// Why an answer holds no scores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoAnswer {
    /// It says that a remote model gave it.
    Remote,
    /// It is not what the server sends.
    NotUnderstood,
    /// A score is missing or out of range.
    NoScores(String),
}

/// Whether `message` is what llama.cpp says of a prompt that does not fit:
/// `request (28030 tokens) exceeds the available context size (16384 tokens)`.
#[must_use]
pub fn exceeds_the_context(message: &str) -> bool {
    message.contains("exceeds") && message.contains("context")
}

/// Why a scorer cannot be used, or gave no scores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScorerError {
    /// The address is none of this machine.
    Address(InvalidAddress),
    /// The address has a path or a query.
    NotAnOrigin,
    /// The model's name says that it runs remotely.
    CloudName(String),
    /// The server says that the model runs remotely.
    Remote(String),
    /// The server does not have the model.
    NotInstalled(String),
    /// The HTTP client could not be made.
    NoClient,
    /// The server could not be connected to, or broke off its answer.
    Unreachable,
    /// The server did not answer within this time.
    TimedOut(Duration),
    /// The server answered with another status than `200`, and this text.
    Refused(u16, String),
    /// The prompt has more tokens than the model's context, however much of
    /// the text was left out.
    TooLong,
    /// The server's answer is not what Ollama sends.
    NotUnderstood,
    /// The model's answer does not hold the five scores.
    NoScores(String),
}

impl fmt::Display for ScorerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(why) => write!(
                f,
                "the scorer's address cannot be used: {why}. Plans are sent to it, and must not leave this machine"
            ),
            Self::NotAnOrigin => f.write_str(
                "the scorer's address cannot be used: it must hold no path and no query, as in `http://127.0.0.1:11434`",
            ),
            Self::CloudName(model) => write!(
                f,
                "the model {model} runs remotely, by its name; plans must not leave this machine, so name a model that runs on it"
            ),
            Self::Remote(model) => write!(
                f,
                "the server says that the model {model} runs remotely; plans must not leave this machine, so name a model that runs on it"
            ),
            Self::NotInstalled(model) => write!(
                f,
                "the server does not have the model {model}; get it with `ollama pull {model}`"
            ),
            Self::NoClient => f.write_str("the HTTP client for the scorer could not be made"),
            Self::Unreachable => {
                f.write_str("the scorer could not be reached, or broke off its answer")
            }
            Self::TimedOut(limit) => {
                write!(f, "the scorer did not answer within {} s", limit.as_secs())
            }
            Self::Refused(status, message) => {
                write!(f, "the scorer answered with status {status}: {message}")
            }
            Self::TooLong => f.write_str("the text is too long for the model's context"),
            Self::NotUnderstood => f.write_str("the scorer's answer is not what Ollama sends"),
            Self::NoScores(why) => write!(f, "the model gave no scores: {why}"),
        }
    }
}

impl std::error::Error for ScorerError {}

impl From<InvalidAddress> for ScorerError {
    fn from(why: InvalidAddress) -> Self {
        Self::Address(why)
    }
}

/// Where a scorer is: the address of a server on this machine, and the name of
/// a model that is not known to run elsewhere. Nothing was asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScorerAddress {
    url: Url,
    model: String,
}

impl ScorerAddress {
    /// Checks the server's `address` and the name of the `model`.
    ///
    /// # Errors
    ///
    /// [`ScorerError::Address`] when the address is none of this machine,
    /// [`ScorerError::NotAnOrigin`] when it has a path or a query, and
    /// [`ScorerError::CloudName`] when the model runs remotely by its name.
    pub fn new(address: &str, model: &str) -> Result<Self, ScorerError> {
        let url = loopback::address(address)?;
        if url.path() != "/" || url.query().is_some() {
            return Err(ScorerError::NotAnOrigin);
        }
        // Ollama passes such a name on without having the model, so asking it
        // about the model is not enough. Names are case-insensitive there.
        let name = model.to_ascii_lowercase();
        if name.ends_with(":cloud") || name.ends_with("-cloud") {
            return Err(ScorerError::CloudName(model.to_owned()));
        }
        Ok(Self {
            url,
            model: model.to_owned(),
        })
    }

    /// The port that the server listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        // The scheme is `http`, whose port is the default.
        self.url.port_or_known_default().unwrap_or(80)
    }
}

/// The fields by which Ollama says that a model runs elsewhere.
#[derive(Deserialize)]
struct Remote {
    #[serde(default)]
    remote_model: Option<String>,
    #[serde(default)]
    remote_host: Option<String>,
}

impl Remote {
    fn check(&self, model: &str) -> Result<(), ScorerError> {
        let named = |r: &Option<String>| r.as_ref().is_some_and(|r| !r.is_empty());
        if named(&self.remote_model) || named(&self.remote_host) {
            Err(ScorerError::Remote(model.to_owned()))
        } else {
            Ok(())
        }
    }
}

#[derive(Deserialize)]
struct Shown {
    #[serde(flatten)]
    remote: Remote,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    details: Details,
}

#[derive(Default, Deserialize)]
struct Details {
    #[serde(default)]
    quantization_level: String,
    #[serde(default)]
    runner: String,
}

#[derive(Deserialize)]
struct Tags {
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    digest: String,
    #[serde(flatten)]
    remote: Remote,
}

#[derive(Deserialize)]
struct Running {
    models: Vec<Loaded>,
}

/// A model that the server holds in memory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Loaded {
    /// Its name.
    pub name: String,
    /// The memory it takes, in bytes, as the server says.
    pub size: u64,
}

/// What a scorer said of one text.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The scores and the tokens.
    pub answer: Answer,
    /// The limit at which the server took the text, in characters.
    pub max_input_chars: usize,
    /// How long it took, requests refused for their length included.
    pub seconds: f64,
}

/// A model that a server on this machine has.
#[derive(Debug)]
pub struct LocalModel {
    address: ScorerAddress,
    digest: String,
    quantization: String,
    runner: String,
    capabilities: Vec<String>,
    timeout: Duration,
    client: Client,
    runtime: Runtime,
}

impl LocalModel {
    /// Asks the server at `address` about its model, and sends no text. Each
    /// request may take `timeout`.
    ///
    /// # Errors
    ///
    /// [`ScorerError::Remote`] when the server says that the model runs
    /// remotely, [`ScorerError::NotInstalled`] when it does not have it, and
    /// [`ScorerError::NoClient`], [`ScorerError::Unreachable`],
    /// [`ScorerError::TimedOut`], [`ScorerError::Refused`] or
    /// [`ScorerError::NotUnderstood`] when it cannot be asked.
    ///
    /// # Panics
    ///
    /// On a thread that runs asynchronous code, because it waits for the
    /// answer. Every method that asks the server does so too, and so does
    /// dropping the model there.
    pub fn connect(address: ScorerAddress, timeout: Duration) -> Result<Self, ScorerError> {
        let client = loopback::client()
            .timeout(timeout)
            .build()
            .map_err(|_| ScorerError::NoClient)?;
        // The client is asynchronous, and its callers are not.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| ScorerError::NoClient)?;
        let mut found = Self {
            address,
            digest: String::new(),
            quantization: String::new(),
            runner: String::new(),
            capabilities: Vec::new(),
            timeout,
            client,
            runtime,
        };
        let model = found.address.model.clone();
        let not_there = |e| match e {
            ScorerError::Refused(404, _) => ScorerError::NotInstalled(model.clone()),
            e => e,
        };
        let shown: Shown = found
            .post("api/show", &serde_json::json!({ "model": model }))
            .map_err(not_there)?;
        shown.remote.check(&model)?;
        let tags: Tags = found.get("api/tags")?;
        let tag = tags
            .models
            .into_iter()
            .find(|t| found.is_name(&t.name))
            .ok_or_else(|| ScorerError::NotInstalled(model.clone()))?;
        tag.remote.check(&model)?;
        found.digest = tag.digest;
        found.quantization = shown.details.quantization_level;
        found.runner = shown.details.runner;
        found.capabilities = shown.capabilities;
        Ok(found)
    }

    /// Its name, as it was given.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.address.model
    }

    /// Whether `name` is the server's name for it. One without a tag means the
    /// tag `latest`.
    #[must_use]
    pub fn is_name(&self, name: &str) -> bool {
        let latest = format!("{}:latest", self.name());
        name.eq_ignore_ascii_case(self.name()) || name.eq_ignore_ascii_case(&latest)
    }

    /// What it can do, as the server lists it.
    #[must_use]
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// The precision of its weights, such as `Q4_K_M`; empty when the server
    /// does not say.
    #[must_use]
    pub fn quantization(&self) -> &str {
        &self.quantization
    }

    /// The models that the server holds in memory.
    ///
    /// # Errors
    ///
    /// When the server cannot be asked, as for [`connect`](Self::connect).
    ///
    /// # Panics
    ///
    /// As for [`connect`](Self::connect).
    pub fn loaded(&self) -> Result<Vec<Loaded>, ScorerError> {
        self.get::<Running>("api/ps").map(|r| r.models)
    }

    /// Takes it out of memory. Every kind of model is unloaded this way.
    ///
    /// # Errors
    ///
    /// When the server cannot be asked, as for [`connect`](Self::connect).
    ///
    /// # Panics
    ///
    /// As for [`connect`](Self::connect).
    pub fn unload(&self) -> Result<(), ScorerError> {
        let unload = serde_json::json!({ "model": self.name(), "prompt": "", "keep_alive": 0 });
        self.post::<serde_json::Value>("api/generate", &unload)
            .map(|_| ())
    }

    /// It as a scorer that is asked in this `form`, and shown at most
    /// `max_input_chars` characters of a text.
    #[must_use]
    pub fn scorer(self, form: Box<dyn RequestForm>, max_input_chars: usize) -> LocalScorer {
        LocalScorer {
            model: self,
            form,
            max_input_chars,
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ScorerError> {
        read(&self.ask(self.client.get(self.url(path)))?)
    }

    fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T, ScorerError> {
        read(&self.send(path, body.to_string())?)
    }

    /// Posts a JSON `body`, and gives the body of the answer.
    fn send(&self, path: &str, body: String) -> Result<Vec<u8>, ScorerError> {
        let request = self.client.post(self.url(path));
        self.ask(
            request
                .header(header::CONTENT_TYPE, "application/json")
                .body(body),
        )
    }

    fn url(&self, path: &str) -> Url {
        let mut url = self.address.url.clone();
        url.set_path(path);
        url
    }

    fn ask(&self, request: reqwest::RequestBuilder) -> Result<Vec<u8>, ScorerError> {
        let failed = |e: reqwest::Error| {
            if e.is_timeout() {
                ScorerError::TimedOut(self.timeout)
            } else {
                ScorerError::Unreachable
            }
        };
        let answered = async {
            let response = request.send().await?;
            Ok((response.status(), response.bytes().await?))
        };
        let (status, body) = self.runtime.block_on(answered).map_err(failed)?;
        if status != StatusCode::OK {
            #[derive(Deserialize)]
            struct Failed {
                error: String,
            }
            let said = serde_json::from_slice::<Failed>(&body)
                .map_or_else(|_| "it gave no reason".to_owned(), |f| f.error);
            return Err(ScorerError::Refused(status.as_u16(), said));
        }
        Ok(body.into())
    }
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, ScorerError> {
    serde_json::from_slice(body).map_err(|_| ScorerError::NotUnderstood)
}

/// A model on this machine that gives scores.
#[derive(Debug)]
pub struct LocalScorer {
    model: LocalModel,
    form: Box<dyn RequestForm>,
    max_input_chars: usize,
}

impl LocalScorer {
    /// The model.
    #[must_use]
    pub fn model(&self) -> &LocalModel {
        &self.model
    }

    /// The form it is asked in.
    #[must_use]
    pub fn form(&self) -> &dyn RequestForm {
        &*self.form
    }

    /// Who it is, for a coefficients file.
    #[must_use]
    pub fn id(&self) -> ScorerId {
        let (name, digest) = (self.model.name(), &self.model.digest);
        ScorerId {
            definition_sha256: self
                .form
                .definition_sha256(name, digest, self.max_input_chars),
            digest: Some(digest.clone()),
            max_input_chars: self.max_input_chars,
            model: name.to_owned(),
            num_ctx: self.form.num_ctx(),
            prompt_sha256: self.form.prompt_hashes(),
            seed: self.form.seed(),
        }
    }

    /// The scores of `input`. When the server refuses it for its length, it is
    /// asked again with less of the text.
    ///
    /// # Errors
    ///
    /// [`ScorerError::TooLong`] when the shortest text is refused too,
    /// [`ScorerError::NoScores`] when the answer is not the five numbers,
    /// [`ScorerError::Remote`] when the server says that a remote model gave
    /// it, and otherwise as for [`LocalModel::connect`].
    ///
    /// # Panics
    ///
    /// As for [`LocalModel::connect`].
    pub fn score(&self, input: &Input<'_>) -> Result<Scored, ScorerError> {
        let started = Instant::now();
        let name = self.model.name();
        let mut refused = None;
        for limit in limits(self.max_input_chars) {
            let prompt = self.form.prompt(input, limit);
            // Less of a text that is shorter anyway is the same prompt.
            if refused.as_ref() == Some(&prompt) {
                continue;
            }
            let body = self.form.body(name, &prompt);
            let answer = match self.model.send(self.form.path(), body) {
                Err(ScorerError::Refused(status, said)) if self.form.too_long(status, &said) => {
                    refused = Some(prompt);
                    continue;
                }
                answer => answer?,
            };
            return Ok(Scored {
                answer: self.form.read(&answer).map_err(|e| match e {
                    NoAnswer::Remote => ScorerError::Remote(name.to_owned()),
                    NoAnswer::NotUnderstood => ScorerError::NotUnderstood,
                    NoAnswer::NoScores(why) => ScorerError::NoScores(why),
                })?,
                max_input_chars: limit,
                seconds: started.elapsed().as_secs_f64(),
            });
        }
        Err(ScorerError::TooLong)
    }

    /// Unloads the model after an answer, if it is one that has to be. It is a
    /// step of its own, because its memory can only be measured before.
    ///
    /// # Errors
    ///
    /// As for [`LocalModel::unload`].
    ///
    /// # Panics
    ///
    /// As for [`LocalModel::connect`].
    pub fn settle(&self) -> Result<(), ScorerError> {
        if self.form.unload_after_answer(&self.model.runner) {
            self.model.unload()
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::fake_scorer::{FakeModel, FakeScorer, Reply};
    use crate::measure::estimate_history::forms::form_of;
    use crate::measure::estimate_history::formula::tests::{scores, tenths};
    use crate::measure::estimate_history::scorer::MAX_INPUT_CHARS;

    const LIMIT: Duration = Duration::from_secs(20);

    fn connect(server: &FakeScorer, model: &str) -> Result<LocalScorer, ScorerError> {
        let model = LocalModel::connect(ScorerAddress::new(&server.url(), model)?, LIMIT)?;
        let form = form_of(model.capabilities()).expect("a form");
        Ok(model.scorer(form, MAX_INPUT_CHARS))
    }

    /// The kinds of model there are, by the name `m:4b`.
    fn kinds() -> [FakeModel; 2] {
        [FakeModel::local("m:4b"), FakeModel::decides("m:4b")]
    }

    /// A server with this model, and a scorer that asks it.
    fn scorer_of(
        model: FakeModel,
        answer: impl Fn(&str) -> Reply + Send + Sync + 'static,
    ) -> (FakeScorer, LocalScorer) {
        let server = FakeScorer::start(model, answer);
        let scorer = connect(&server, "m:4b").expect("a scorer");
        (server, scorer)
    }

    /// The same with a general model.
    fn scorer(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (FakeScorer, LocalScorer) {
        scorer_of(FakeModel::local("m:4b"), answer)
    }

    #[test]
    fn only_an_address_of_this_machine_and_a_model_on_it_are_accepted() {
        for address in [
            "http://127.0.0.1:11434",
            "http://localhost:11434/",
            "http://[::1]:11434",
        ] {
            assert!(ScorerAddress::new(address, "m:4b").is_ok(), "{address}");
        }
        for (address, why) in [
            ("127.0.0.1:11434", InvalidAddress::NotAUrl),
            ("https://127.0.0.1", InvalidAddress::NotHttp),
            ("http://192.0.2.1:11434", InvalidAddress::NotLoopback),
            ("http://scorer.example.test", InvalidAddress::NotLoopback),
            ("http://127.0.0.1.example.test", InvalidAddress::NotLoopback),
            ("http://127.0.0.1@example.test", InvalidAddress::NotLoopback),
            ("http://ed@127.0.0.1:11434", InvalidAddress::UserInfo),
        ] {
            let e = ScorerAddress::new(address, "m:4b").expect_err(address);
            assert_eq!(e, ScorerError::Address(why), "{address}");
        }
        for address in ["http://127.0.0.1:1/api", "http://127.0.0.1:1/?to=x"] {
            let e = ScorerAddress::new(address, "m:4b").expect_err(address);
            assert_eq!(e, ScorerError::NotAnOrigin, "{address}");
        }
        for model in ["m:cloud", "m:120b-cloud", "M:Cloud"] {
            let e = ScorerAddress::new("http://127.0.0.1:1", model).expect_err(model);
            assert_eq!(e, ScorerError::CloudName(model.to_owned()));
        }
        assert!(ScorerAddress::new("http://127.0.0.1:1", "cloudy:4b").is_ok());
    }

    #[test]
    fn a_general_model_is_asked_in_one_prompt() {
        let (server, scorer) = scorer(|_| Reply::Scores([1.0, 2.0, 3.0, 4.0, 5.0]));
        let input = Input::Body("Paint the shed.");
        let scored = scorer.score(&input).expect("scores");
        assert_eq!(scored.answer.scores, scores([1, 2, 3, 4, 5]));
        assert_eq!(scored.answer.output_tokens, 45);
        assert_eq!(scored.max_input_chars, MAX_INPUT_CHARS);
        let asked = server.requests().pop().expect("a request");
        assert_eq!(asked.path, "/api/generate");
        let score = serde_json::json!({"type": "integer", "enum": [1, 2, 3, 4, 5]});
        assert_eq!(
            asked.body,
            serde_json::json!({
                "model": "m:4b",
                "prompt": scorer.form().prompt(&input, MAX_INPUT_CHARS),
                "system": "You judge software work. You answer with JSON only.",
                "stream": false,
                "truncate": false,
                "format": {
                    "type": "object",
                    "properties": {
                        "ambiguity": score,
                        "subtlety": score,
                        "verification": score,
                        "coupling": score,
                        "size": score,
                    },
                    "required": ["ambiguity", "subtlety", "verification", "coupling", "size"],
                },
                "options": {
                    "temperature": 0,
                    "seed": 1,
                    "num_ctx": 16384,
                    "num_predict": 256,
                    "presence_penalty": 0,
                    "frequency_penalty": 0,
                    "repeat_penalty": 1,
                },
            })
        );
        let model = scorer.model();
        let loaded = Loaded {
            name: "m:4b".to_owned(),
            size: 5_000_000_000,
        };
        assert_eq!(model.loaded(), Ok(vec![loaded]));
        assert_eq!(model.unload(), Ok(()));
        assert_eq!(model.loaded(), Ok(Vec::new()));
        assert_eq!(model.quantization(), "Q4_K_M");
        let id = scorer.id();
        assert_eq!(id.digest.as_deref(), Some("digest-of-m:4b"));
        assert_eq!((id.num_ctx, id.seed), (Some(16_384), Some(1)));
    }

    #[test]
    fn a_decision_model_is_asked_five_questions_about_the_same_text() {
        let (server, scorer) = scorer_of(FakeModel::decides("m:4b"), |_| {
            Reply::Scores([1.0, 2.5, 3.0, 4.2, 5.0])
        });
        let input = Input::Body("Paint the shed.");
        let scored = scorer.score(&input).expect("scores");
        assert_eq!(scored.answer.scores, tenths([10, 25, 30, 42, 50]));
        let asked = server.requests().pop().expect("a request");
        assert_eq!(asked.path, "/v1/systemone");
        let wording = input.wording();
        let questions: serde_json::Map<String, serde_json::Value> = Scores::NAMES
            .into_iter()
            .zip(&wording.scales)
            .map(|(name, scale)| {
                let question = serde_json::json!({
                    "type": "score",
                    "instructions": format!("{}\n\n{}", wording.opening, scale.question),
                    "criteria": scale.levels,
                });
                (name.to_owned(), question)
            })
            .collect();
        assert_eq!(
            asked.body,
            serde_json::json!({
                "model": "m:4b",
                "state": "Paint the shed.",
                "questions": questions,
            })
        );
        // What is hashed as its prompt is what was sent.
        let prompt = scorer.form().prompt(&input, MAX_INPUT_CHARS);
        let mut sent = asked.body;
        sent.as_object_mut().expect("an object").remove("model");
        assert_eq!(serde_json::from_str(&prompt).ok(), Some(sent));
        let places = Scores::NAMES.map(|n| prompt.find(&format!("\"{n}\":{{")));
        assert!(places.is_sorted() && places[0].is_some(), "{places:?}");
        let id = scorer.id();
        assert_eq!((id.num_ctx, id.seed), (None, None));
    }

    #[test]
    fn what_settles_an_answer_is_in_the_definition() {
        let id = |model: FakeModel, limit: usize| {
            let server = FakeScorer::start(model, |_| Reply::HangUp);
            let address = ScorerAddress::new(&server.url(), "m:4b").expect("an address");
            let model = LocalModel::connect(address, LIMIT).expect("a model");
            let form = form_of(model.capabilities()).expect("a form");
            model.scorer(form, limit).id().definition_sha256
        };
        let thinks = || FakeModel {
            capabilities: vec!["completion".to_owned(), "thinking".to_owned()],
            ..FakeModel::local("m:4b")
        };
        let other_weights = || FakeModel {
            digest: "other".to_owned(),
            ..FakeModel::local("m:4b")
        };
        let [general, decides] = kinds();
        let ids = [
            id(general.clone(), 45_000),
            id(general, 22_500),
            id(decides, 45_000),
            id(thinks(), 45_000),
            id(other_weights(), 45_000),
        ];
        let distinct: std::collections::BTreeSet<&String> = ids.iter().collect();
        assert_eq!(distinct.len(), ids.len());
        assert_eq!(id(thinks(), 45_000), ids[3]);
    }

    #[test]
    fn a_model_that_can_think_is_told_not_to() {
        let mut model = FakeModel::local("m:4b");
        model.capabilities.push("thinking".to_owned());
        let (server, scorer) = scorer_of(model, |_| Reply::Scores([3.0; 5]));
        scorer.score(&Input::Body("x")).expect("scores");
        let asked = server.requests().pop().expect("a request");
        assert_eq!(asked.body["think"], false);
    }

    #[test]
    fn only_a_general_model_on_mlx_is_unloaded_after_an_answer() {
        let unloaded = |model: FakeModel, runner: &str| {
            let runner = runner.to_owned();
            let (server, scorer) =
                scorer_of(FakeModel { runner, ..model }, |_| Reply::Scores([3.0; 5]));
            scorer.score(&Input::Body("x")).expect("scores");
            assert!(server.is_loaded(), "its memory is still to be measured");
            scorer.settle().expect("settled");
            !server.is_loaded()
        };
        let [general, decides] = kinds();
        assert!(unloaded(general.clone(), "mlx"));
        assert!(!unloaded(general, "llamacpp"));
        assert!(!unloaded(decides, "mlx"));
    }

    #[test]
    fn a_model_the_server_calls_remote_is_sent_no_text() {
        let host = || Some("https://models.example.test".to_owned());
        for kind in kinds() {
            for (show, tags) in [(host(), None), (None, host())] {
                let model = FakeModel {
                    remote_in_show: show,
                    remote_in_tags: tags,
                    ..kind.clone()
                };
                let server = FakeScorer::start(model, |_| Reply::Scores([3.0; 5]));
                let e = connect(&server, "m:4b").expect_err("remote");
                assert_eq!(e, ScorerError::Remote("m:4b".to_owned()));
                assert_eq!(server.texts(), [""; 0]);
            }
        }
        // One that says so only with its answer is not asked again.
        let (_server, scorer) = scorer(|_| Reply::Remote("https://x.test".to_owned(), [3.0; 5]));
        let e = scorer.score(&Input::Body("x")).expect_err("remote");
        assert_eq!(e, ScorerError::Remote("m:4b".to_owned()));
    }

    #[test]
    fn a_model_the_server_does_not_have_is_named() {
        let server = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::HangUp);
        let e = connect(&server, "n:4b").expect_err("not there");
        assert!(e.to_string().contains("`ollama pull n:4b`"), "{e}");
        // Without a tag it is the latest.
        let server = FakeScorer::start(FakeModel::local("m:latest"), |_| Reply::HangUp);
        assert!(connect(&server, "m").is_ok());
    }

    #[test]
    fn a_model_that_neither_writes_nor_decides_has_no_form() {
        assert!(form_of(&["embedding".to_owned()]).is_none());
        let both = ["decision", "completion"].map(str::to_owned);
        assert_eq!(form_of(&both).expect("a form").path(), "api/generate");
    }

    #[test]
    fn a_redirect_is_not_followed() {
        for kind in kinds() {
            let other = FakeScorer::start(kind.clone(), |_| Reply::Scores([3.0; 5]));
            let to = format!("{}/api/generate", other.url());
            let (_server, scorer) = scorer_of(kind, move |_| Reply::Redirect(to.clone()));
            let e = scorer.score(&Input::Body("x")).expect_err("a redirect");
            assert!(matches!(e, ScorerError::Refused(307, _)), "{e:?}");
            assert_eq!(other.requests(), []);
        }
    }

    #[test]
    fn a_text_refused_for_its_length_is_sent_again_by_half() {
        let body = "word ".repeat(20_000);
        let input = Input::Body(&body);
        let tried: Vec<usize> = limits(MAX_INPUT_CHARS).collect();
        // A decision model's server has two ways to say it, and MLX a third.
        let refusals = [
            (FakeModel::local("m:4b"), Reply::TooLong),
            (FakeModel::decides("m:4b"), Reply::TooLong),
            (
                FakeModel::decides("m:4b"),
                Reply::Status(413, "text and schema must not exceed 64 KiB".to_owned()),
            ),
            (
                FakeModel::decides("m:4b"),
                Reply::Status(
                    400,
                    "question needs 45102 tokens with state and images; limit is 32768".to_owned(),
                ),
            ),
        ];
        for (model, refusal) in refusals {
            let refusing = |times: usize| {
                let refusal = refusal.clone();
                let asked = AtomicUsize::new(0);
                scorer_of(model.clone(), move |_| {
                    if asked.fetch_add(1, Ordering::SeqCst) < times {
                        refusal.clone()
                    } else {
                        Reply::Scores([3.0; 5])
                    }
                })
            };
            let (server, halved) = refusing(1);
            let scored = halved.score(&input).expect("scores");
            assert_eq!(scored.max_input_chars, tried[1], "{refusal:?}");
            let sent = server.texts();
            assert_eq!(sent.len(), 2);
            for (text, limit) in sent.iter().zip(&tried) {
                assert!(text.contains(&input.shown(*limit).text), "{limit}");
            }

            let (server, never) = refusing(usize::MAX);
            assert_eq!(never.score(&input), Err(ScorerError::TooLong));
            assert_eq!(server.texts().len(), 3);
            // A short text is the same at half the limit, and is not sent
            // again.
            let short = Input::Body("Paint the shed.");
            assert_eq!(never.score(&short), Err(ScorerError::TooLong));
            assert_eq!(server.texts().len(), 4);
        }
    }

    #[test]
    fn what_is_no_answer_gives_no_scores() {
        let failed = |kind: FakeModel, reply: Reply| {
            let (_server, scorer) = scorer_of(kind, move |_| reply.clone());
            scorer.score(&Input::Body("x")).expect_err("no scores")
        };
        let [general, decides] = kinds();
        for (kind, reply) in [
            (&general, Reply::Text("{\"ambiguity\": 9}".to_owned())),
            (&general, Reply::Scores([1.0, 2.0, 3.5, 4.0, 5.0])),
            (&decides, Reply::Scores([1.0, 2.0, 3.5, 4.0, 5.5])),
        ] {
            let e = failed(kind.clone(), reply);
            assert!(matches!(e, ScorerError::NoScores(_)), "{e:?}");
        }
        for kind in kinds() {
            assert_eq!(
                failed(kind.clone(), Reply::HangUp),
                ScorerError::Unreachable
            );
            let status = Reply::Status(500, "out of memory".to_owned());
            let refused = ScorerError::Refused(500, "out of memory".to_owned());
            assert_eq!(failed(kind, status), refused);
        }
    }
}
