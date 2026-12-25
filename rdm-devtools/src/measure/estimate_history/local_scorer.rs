//! Asks a model that Ollama serves on this machine for the scores of a text.
//!
//! The text is somebody's plan, so it must not leave the machine. The server's
//! address has to be a loopback one, and the client goes nowhere else
//! ([`rdm_server::loopback`]). Ollama can also pass a prompt on to a model that
//! runs remotely, so a model is refused when its name or the server says it is
//! such a one, before any text is sent. A server that forwarded text and did
//! not say so would go unnoticed.
//!
//! The API is Ollama's own: `POST /api/show`, `GET /api/tags`, `GET /api/ps`
//! and `POST /api/generate`.

use std::fmt;
use std::time::{Duration, Instant};

use rdm_server::loopback::{self, InvalidAddress};
use reqwest::{Client, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

use super::formula::{ScorerId, Scores};
use super::scorer::{Input, MAX_INPUT_CHARS, prompt_hashes, read_answer, sha256};

/// How long one request may take, loading the model included.
pub const TIMEOUT: Duration = Duration::from_secs(600);

/// The context a model runs with, in tokens. It has room for
/// [`MAX_INPUT_CHARS`] of ordinary English, and more would cost memory.
const NUM_CTX: u32 = 16_384;

/// The longest answer, in tokens. Five scores take about 45. A model that
/// falls into printing blanks, which JSON allows, is stopped here.
const NUM_PREDICT: u32 = 256;

const SEED: u64 = 1;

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
}

/// A number from 1 to 5, in the schema of an answer.
#[derive(Serialize)]
struct ScoreSchema {
    r#type: &'static str,
    r#enum: [u8; 5],
}

const SCORE: ScoreSchema = ScoreSchema {
    r#type: "integer",
    r#enum: [1, 2, 3, 4, 5],
};

/// The schema of an answer. The model writes the fields in the order in which
/// they stand here, which is that of the prompt; a JSON map would sort them.
#[derive(Serialize)]
struct AnswerSchema {
    r#type: &'static str,
    properties: AnswerProperties,
    required: [&'static str; 5],
}

#[derive(Serialize)]
struct AnswerProperties {
    ambiguity: ScoreSchema,
    subtlety: ScoreSchema,
    verification: ScoreSchema,
    coupling: ScoreSchema,
    size: ScoreSchema,
}

const ANSWER: AnswerSchema = AnswerSchema {
    r#type: "object",
    properties: AnswerProperties {
        ambiguity: SCORE,
        subtlety: SCORE,
        verification: SCORE,
        coupling: SCORE,
        size: SCORE,
    },
    required: Scores::NAMES,
};

#[derive(Serialize)]
struct Options {
    num_ctx: u32,
    num_predict: u32,
    seed: u64,
    temperature: u8,
}

const OPTIONS: Options = Options {
    num_ctx: NUM_CTX,
    num_predict: NUM_PREDICT,
    seed: SEED,
    temperature: 0,
};

/// What a request says beside the model and the prompt.
#[derive(Serialize)]
struct Settings {
    format: AnswerSchema,
    options: Options,
    stream: bool,
    /// Left out for a model that cannot think, which would refuse it.
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    /// A prompt that is too long is refused. By default the server cuts it
    /// without a word.
    truncate: bool,
}

impl Settings {
    fn of(can_think: bool) -> Self {
        Self {
            format: ANSWER,
            options: OPTIONS,
            stream: false,
            think: can_think.then_some(false),
            truncate: false,
        }
    }
}

#[derive(Serialize)]
struct Generate<'a> {
    model: &'a str,
    prompt: &'a str,
    #[serde(flatten)]
    settings: Settings,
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

#[derive(Deserialize)]
struct Generated {
    response: String,
    #[serde(flatten)]
    remote: Remote,
    #[serde(default)]
    prompt_eval_count: u64,
    #[serde(default)]
    eval_count: u64,
}

/// What a scorer said of one text.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The scores.
    pub scores: Scores,
    /// The limit of the prompt that the server took, in characters of input.
    pub max_input_chars: usize,
    /// How long it took, requests refused for their length included.
    pub seconds: f64,
    /// The tokens of the prompt.
    pub input_tokens: u64,
    /// The tokens of the answer.
    pub output_tokens: u64,
}

/// A model on this machine that gives scores.
#[derive(Debug)]
pub struct LocalScorer {
    address: ScorerAddress,
    digest: String,
    quantization: String,
    can_think: bool,
    timeout: Duration,
    client: Client,
    runtime: Runtime,
}

impl LocalScorer {
    /// Asks the server at `address` about its model, and sends no text. Each
    /// request may take `timeout`.
    ///
    /// It must not be called, nor any method of what it returns, on a thread
    /// that runs asynchronous code.
    ///
    /// # Errors
    ///
    /// [`ScorerError::Remote`] when the server says that the model runs
    /// remotely, [`ScorerError::NotInstalled`] when it does not have it, and
    /// [`ScorerError::NoClient`], [`ScorerError::Unreachable`],
    /// [`ScorerError::TimedOut`], [`ScorerError::Refused`] or
    /// [`ScorerError::NotUnderstood`] when it cannot be asked.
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
        let mut scorer = Self {
            address,
            digest: String::new(),
            quantization: String::new(),
            can_think: false,
            timeout,
            client,
            runtime,
        };
        let model = scorer.address.model.clone();
        let not_there = |e| match e {
            ScorerError::Refused(404, _) => ScorerError::NotInstalled(model.clone()),
            e => e,
        };
        let shown: Shown = scorer
            .post("api/show", &serde_json::json!({ "model": model }))
            .map_err(not_there)?;
        shown.remote.check(&model)?;
        let tags: Tags = scorer.get("api/tags")?;
        // A name without a tag means the tag `latest`.
        let latest = format!("{model}:latest");
        let tag = tags
            .models
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(&model) || t.name.eq_ignore_ascii_case(&latest))
            .ok_or_else(|| ScorerError::NotInstalled(model.clone()))?;
        tag.remote.check(&model)?;
        scorer.digest = tag.digest;
        scorer.quantization = shown.details.quantization_level;
        scorer.can_think = shown.capabilities.iter().any(|c| c == "thinking");
        Ok(scorer)
    }

    /// The model's name, as it was given.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.address.model
    }

    /// The precision of the model's weights, such as `Q4_K_M`; empty when the
    /// server does not say.
    #[must_use]
    pub fn quantization(&self) -> &str {
        &self.quantization
    }

    /// Who it is, for a coefficients file.
    #[must_use]
    pub fn id(&self) -> ScorerId {
        #[derive(Serialize)]
        struct Definition<'a> {
            digest: &'a str,
            max_input_chars: usize,
            model: &'a str,
            #[serde(flatten)]
            settings: Settings,
        }
        let definition = serde_json::to_string(&Definition {
            digest: &self.digest,
            max_input_chars: MAX_INPUT_CHARS,
            model: self.model(),
            settings: Settings::of(self.can_think),
        })
        .expect("strings, numbers and lists of them always have a JSON form");
        ScorerId {
            definition_sha256: sha256(&definition),
            digest: Some(self.digest.clone()),
            max_input_chars: MAX_INPUT_CHARS,
            model: self.model().to_owned(),
            num_ctx: Some(NUM_CTX),
            prompt_sha256: prompt_hashes(),
            seed: Some(SEED),
        }
    }

    /// The scores of `input`. When the server refuses the prompt for its
    /// length, it is asked again with less of the text.
    ///
    /// # Errors
    ///
    /// [`ScorerError::TooLong`] when the shortest prompt is refused too,
    /// [`ScorerError::NoScores`] when the answer is not the five numbers,
    /// [`ScorerError::Remote`] when the server says that a remote model gave
    /// it, and otherwise as for [`connect`](Self::connect).
    pub fn score(&self, input: &Input<'_>) -> Result<Scored, ScorerError> {
        let started = Instant::now();
        let mut refused = None;
        for limit in Input::limits() {
            let prompt = input.prompt(limit).text;
            // Less of a text that is shorter anyway is the same prompt.
            if refused.as_ref() == Some(&prompt) {
                continue;
            }
            match self.generate(&prompt) {
                Err(ScorerError::TooLong) => refused = Some(prompt),
                Err(e) => return Err(e),
                Ok(answer) => {
                    return Ok(Scored {
                        scores: read_answer(&answer.response).map_err(ScorerError::NoScores)?,
                        max_input_chars: limit,
                        seconds: started.elapsed().as_secs_f64(),
                        input_tokens: answer.prompt_eval_count,
                        output_tokens: answer.eval_count,
                    });
                }
            }
        }
        Err(ScorerError::TooLong)
    }

    fn generate(&self, prompt: &str) -> Result<Generated, ScorerError> {
        let asked = Generate {
            model: self.model(),
            prompt,
            settings: Settings::of(self.can_think),
        };
        let answer: Generated = self.post("api/generate", &asked).map_err(|e| match e {
            // `request (28030 tokens) exceeds the available context size …`.
            ScorerError::Refused(400, m) if m.contains("exceeds") && m.contains("context") => {
                ScorerError::TooLong
            }
            e => e,
        })?;
        answer.remote.check(self.model())?;
        Ok(answer)
    }

    /// The models that the server holds in memory.
    ///
    /// # Errors
    ///
    /// When the server cannot be asked, as for [`connect`](Self::connect).
    pub fn loaded(&self) -> Result<Vec<Loaded>, ScorerError> {
        self.get::<Running>("api/ps").map(|r| r.models)
    }

    /// Takes the model out of memory.
    ///
    /// # Errors
    ///
    /// When the server cannot be asked, as for [`connect`](Self::connect).
    pub fn unload(&self) -> Result<(), ScorerError> {
        let unload = serde_json::json!({ "model": self.model(), "prompt": "", "keep_alive": 0 });
        self.post::<serde_json::Value>("api/generate", &unload)
            .map(|_| ())
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ScorerError> {
        self.ask(self.client.get(self.url(path)))
    }

    fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, ScorerError> {
        self.ask(self.client.post(self.url(path)).json(body))
    }

    fn url(&self, path: &str) -> Url {
        let mut url = self.address.url.clone();
        url.set_path(path);
        url
    }

    fn ask<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T, ScorerError> {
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
        serde_json::from_slice(&body).map_err(|_| ScorerError::NotUnderstood)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_scorer::{FakeModel, FakeScorer, Reply};
    use crate::measure::estimate_history::formula::tests::scores;

    const LIMIT: Duration = Duration::from_secs(20);

    fn connect(server: &FakeScorer, model: &str) -> Result<LocalScorer, ScorerError> {
        LocalScorer::connect(ScorerAddress::new(&server.url(), model)?, LIMIT)
    }

    /// A server with the model `m:4b`, and a scorer that asks it.
    fn scorer(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (FakeScorer, LocalScorer) {
        let server = FakeScorer::start(FakeModel::local("m:4b"), answer);
        let scorer = connect(&server, "m:4b").expect("a scorer");
        (server, scorer)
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
    fn a_text_is_scored_by_the_model_on_this_machine() {
        let (server, scorer) = scorer(|_| Reply::Scores([1, 2, 3, 4, 5]));
        let input = Input::Body("Paint the shed.");
        let scored = scorer.score(&input).expect("scores");
        assert_eq!(scored.scores, scores([1, 2, 3, 4, 5]));
        assert_eq!(scored.max_input_chars, MAX_INPUT_CHARS);
        assert_eq!(scored.output_tokens, 45);
        assert_eq!(
            server.requests()[2].body,
            serde_json::json!({
                "model": "m:4b",
                "prompt": input.prompt(MAX_INPUT_CHARS).text,
                "stream": false,
                "truncate": false,
                "format": {
                    "type": "object",
                    "properties": {
                        "ambiguity": {"type": "integer", "enum": [1, 2, 3, 4, 5]},
                        "subtlety": {"type": "integer", "enum": [1, 2, 3, 4, 5]},
                        "verification": {"type": "integer", "enum": [1, 2, 3, 4, 5]},
                        "coupling": {"type": "integer", "enum": [1, 2, 3, 4, 5]},
                        "size": {"type": "integer", "enum": [1, 2, 3, 4, 5]},
                    },
                    "required": ["ambiguity", "subtlety", "verification", "coupling", "size"],
                },
                "options": {"temperature": 0, "seed": 1, "num_ctx": 16384, "num_predict": 256},
            })
        );
        let loaded = Loaded {
            name: "m:4b".to_owned(),
            size: 5_000_000_000,
        };
        assert_eq!(scorer.loaded(), Ok(vec![loaded]));
        assert_eq!(scorer.unload(), Ok(()));
        assert_eq!(scorer.loaded(), Ok(Vec::new()));
        assert_eq!(scorer.id().digest.as_deref(), Some("digest-of-m:4b"));
        assert_eq!(scorer.quantization(), "Q4_K_M");
    }

    #[test]
    fn a_model_that_can_think_is_told_not_to() {
        let thinks = |capable: bool| {
            let mut model = FakeModel::local("m:4b");
            if capable {
                model.capabilities.push("thinking".to_owned());
            }
            let server = FakeScorer::start(model, |_| Reply::Scores([3; 5]));
            let scorer = connect(&server, "m:4b").expect("a scorer");
            scorer.score(&Input::Body("x")).expect("scores");
            (server.requests()[2].body.get("think").cloned(), scorer.id())
        };
        let ((with, one), (without, other)) = (thinks(true), thinks(false));
        assert_eq!((with, without), (Some(false.into()), None));
        assert_ne!(one.definition_sha256, other.definition_sha256);
    }

    #[test]
    fn a_model_the_server_calls_remote_is_sent_no_text() {
        let host = || Some("https://models.example.test".to_owned());
        for (show, tags) in [(host(), None), (None, host())] {
            let model = FakeModel {
                remote_in_show: show,
                remote_in_tags: tags,
                ..FakeModel::local("m:4b")
            };
            let server = FakeScorer::start(model, |_| Reply::Scores([3; 5]));
            let e = connect(&server, "m:4b").expect_err("remote");
            assert_eq!(e, ScorerError::Remote("m:4b".to_owned()));
            assert_eq!(server.prompts(), [""; 0]);
        }
        // One that says so only with its answer is not asked again.
        let (_server, scorer) = scorer(|_| Reply::Remote("https://x.test".to_owned(), [3; 5]));
        let e = scorer.score(&Input::Body("x")).expect_err("remote");
        assert_eq!(e, ScorerError::Remote("m:4b".to_owned()));
    }

    #[test]
    fn a_model_the_server_does_not_have_is_named() {
        let server = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::Scores([3; 5]));
        let e = connect(&server, "n:4b").expect_err("not there");
        assert!(e.to_string().contains("`ollama pull n:4b`"), "{e}");
        // Without a tag it is the latest.
        let server = FakeScorer::start(FakeModel::local("m"), |_| Reply::Scores([3; 5]));
        assert!(connect(&server, "m").is_ok());
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let other = FakeScorer::start(FakeModel::local("m:4b"), |_| Reply::Scores([3; 5]));
        let to = format!("{}/api/generate", other.url());
        let (_server, scorer) = scorer(move |_| Reply::Redirect(to.clone()));
        let e = scorer.score(&Input::Body("x")).expect_err("a redirect");
        assert!(matches!(e, ScorerError::Refused(307, _)), "{e:?}");
        assert_eq!(other.requests(), []);
    }

    #[test]
    fn a_prompt_refused_for_its_length_is_sent_again_with_half_the_text() {
        let body = "word ".repeat(20_000);
        let input = Input::Body(&body);
        let limits: Vec<usize> = Input::limits().collect();
        let taking = |longest: usize| {
            scorer(move |prompt| {
                if prompt.len() > longest {
                    Reply::TooLong
                } else {
                    Reply::Scores([3; 5])
                }
            })
        };
        let (server, halved) = taking(input.prompt(limits[1]).text.len());
        let scored = halved.score(&input).expect("scores");
        assert_eq!(scored.max_input_chars, limits[1]);
        let sent = [0, 1].map(|n| input.prompt(limits[n]).text);
        assert_eq!(server.prompts(), sent);

        let (server, never) = taking(100);
        assert_eq!(never.score(&input), Err(ScorerError::TooLong));
        assert_eq!(server.prompts().len(), 3);
        // A short text is the same at half the limit, and is not sent again.
        assert_eq!(
            never.score(&Input::Body("Paint the shed.")),
            Err(ScorerError::TooLong)
        );
        assert_eq!(server.prompts().len(), 4);
    }

    #[test]
    fn what_is_no_answer_gives_no_scores() {
        let failed = |reply: Reply| {
            let (_server, scorer) = scorer(move |_| reply.clone());
            scorer.score(&Input::Body("x")).expect_err("no scores")
        };
        assert!(matches!(
            failed(Reply::Text("{\"ambiguity\": 9}".to_owned())),
            ScorerError::NoScores(_)
        ));
        assert_eq!(failed(Reply::HangUp), ScorerError::Unreachable);
        assert_eq!(
            failed(Reply::Status(500, "out of memory".to_owned())),
            ScorerError::Refused(500, "out of memory".to_owned())
        );
    }
}
