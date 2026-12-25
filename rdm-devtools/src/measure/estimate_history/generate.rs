//! The request to a general model: one prompt with every question in prose,
//! answered in JSON. It is Ollama's `POST /api/generate`.
//!
//! The fixed text stands first, so that a server that keeps what it has read
//! can use it again for the next item.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use super::formula::Scores;
use super::local_scorer::{Answer, NoAnswer, RequestForm, exceeds_the_context};
use super::scorer::Input;

/// The context the model runs with, in tokens. It has room for
/// [`MAX_INPUT_CHARS`](super::scorer::MAX_INPUT_CHARS) of ordinary English,
/// and more would cost memory.
const NUM_CTX: u32 = 16_384;

/// The longest answer, in tokens. Five scores take about 45. A model that
/// falls into printing blanks, which JSON allows, is stopped here.
const NUM_PREDICT: u32 = 256;

const SEED: u64 = 1;

/// The system text. Some models put one of their own before a request that has
/// none, with today's date in it, and then the same item would be another
/// prompt tomorrow.
const SYSTEM: &str = "You judge software work. You answer with JSON only.";

/// What says that a model runs on Apple's MLX, in `/api/show`.
const MLX: &str = "mlx";

/// The form of a general model's request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Generate {
    /// Whether the model can think. It is told not to then; one that cannot
    /// would refuse to be told.
    pub can_think: bool,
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

/// The options. Each penalty is named, because a model may come with one that
/// punishes giving two scales the same number.
#[derive(Serialize)]
struct Options {
    frequency_penalty: u8,
    num_ctx: u32,
    num_predict: u32,
    presence_penalty: u8,
    repeat_penalty: u8,
    seed: u64,
    temperature: u8,
}

const OPTIONS: Options = Options {
    frequency_penalty: 0,
    num_ctx: NUM_CTX,
    num_predict: NUM_PREDICT,
    presence_penalty: 0,
    repeat_penalty: 1,
    seed: SEED,
    temperature: 0,
};

/// What a request says beside the model and the prompt.
#[derive(Serialize)]
struct Settings {
    format: AnswerSchema,
    options: Options,
    stream: bool,
    system: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    /// A prompt that is too long is refused. By default the server cuts it
    /// without a word.
    truncate: bool,
}

#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    prompt: &'a str,
    #[serde(flatten)]
    settings: Settings,
}

#[derive(Deserialize)]
struct Generated {
    response: String,
    #[serde(default)]
    remote_model: Option<String>,
    #[serde(default)]
    remote_host: Option<String>,
    #[serde(default)]
    prompt_eval_count: u64,
    #[serde(default)]
    eval_count: u64,
}

impl Generate {
    fn settings_of(self) -> Settings {
        Settings {
            format: ANSWER,
            options: OPTIONS,
            stream: false,
            system: SYSTEM,
            think: self.can_think.then_some(false),
            truncate: false,
        }
    }
}

impl RequestForm for Generate {
    fn path(&self) -> &'static str {
        "api/generate"
    }

    fn prompt(&self, input: &Input<'_>, limit: usize) -> String {
        let wording = input.wording();
        let mut prompt = format!(
            "{}\n\nYou give five whole numbers from 1 to 5, and judge each by itself. Use the whole scale: 3 is not a safe middle.\n",
            wording.opening
        );
        for (name, scale) in Scores::NAMES.into_iter().zip(&wording.scales) {
            let _ = writeln!(prompt, "\n{name}: {}", scale.question);
            for (n, level) in (1..).zip(scale.levels) {
                let _ = writeln!(prompt, "  {n}: {level}");
            }
        }
        let form: Vec<String> = Scores::NAMES.map(|name| format!("\"{name}\": 1-5")).into();
        let _ = write!(
            prompt,
            "\nAnswer with JSON only, in this form:\n{{ {} }}\n\nThe text stands between the two marker lines.\n\n--- TEXT ---\n{}\n--- END OF TEXT ---\n\nGive the five numbers for the text above, as JSON.\n",
            form.join(", "),
            input.shown(limit).text
        );
        prompt
    }

    fn body(&self, model: &str, prompt: &str) -> String {
        serde_json::to_string(&Body {
            model,
            prompt,
            settings: self.settings_of(),
        })
        .expect("strings, numbers and lists of them always have a JSON form")
    }

    fn settings(&self) -> String {
        serde_json::to_string(&self.settings_of())
            .expect("strings, numbers and lists of them always have a JSON form")
    }

    fn num_ctx(&self) -> Option<u32> {
        Some(NUM_CTX)
    }

    fn seed(&self) -> Option<u64> {
        Some(SEED)
    }

    fn too_long(&self, status: u16, message: &str) -> bool {
        status == 400 && exceeds_the_context(message)
    }

    fn read(&self, answer: &[u8]) -> Result<Answer, NoAnswer> {
        let answer: Generated =
            serde_json::from_slice(answer).map_err(|_| NoAnswer::NotUnderstood)?;
        let named = |r: &Option<String>| r.as_ref().is_some_and(|r| !r.is_empty());
        if named(&answer.remote_model) || named(&answer.remote_host) {
            return Err(NoAnswer::Remote);
        }
        Ok(Answer {
            scores: read_scores(&answer.response).map_err(NoAnswer::NoScores)?,
            input_tokens: answer.prompt_eval_count,
            output_tokens: answer.eval_count,
        })
    }

    /// On MLX the server keeps what it has read of every prompt, and grows
    /// with each.
    fn unload_after_answer(&self, runner: &str) -> bool {
        runner == MLX
    }
}

/// Reads what a general model wrote.
///
/// # Errors
///
/// When it is not the JSON of [`Scores`]. An answer without one of them, or
/// with one that is not a whole number from 1 to 5, is no answer and is never
/// mended.
pub fn read_scores(written: &str) -> Result<Scores, String> {
    // serde's own message may repeat what the model wrote about the text.
    let no_scores = |e: serde_json::Error| {
        format!(
            "the answer is not JSON with the five numbers from 1 to 5 (character {})",
            e.column()
        )
    };
    let scores: Scores = serde_json::from_str(written.trim()).map_err(no_scores)?;
    match scores.all().iter().find(|s| !s.is_whole()) {
        Some(score) => Err(format!("{} is not a whole number", score.get())),
        None => Ok(scores),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::formula::tests::scores;
    use crate::measure::estimate_history::scorer::MAX_INPUT_CHARS;

    #[test]
    fn the_fixed_text_comes_first_and_is_the_same_for_every_item() {
        let of = |body| Generate::default().prompt(&Input::Body(body), MAX_INPUT_CHARS);
        let (one, other) = (of("Paint the shed."), of("Mend the gate."));
        let same = one.bytes().zip(other.bytes()).take_while(|(a, b)| a == b);
        let fixed = &one[..same.count()];
        assert!(fixed.ends_with("--- TEXT ---\n"), "{fixed}");
        for input in Input::empty() {
            let prompt = Generate::default().prompt(&input, MAX_INPUT_CHARS);
            let wording = input.wording();
            for part in wording.scales.iter().flat_map(|s| s.levels) {
                assert!(prompt.contains(part), "{part}");
            }
        }
    }

    #[test]
    fn an_answer_is_five_whole_numbers_and_is_never_mended() {
        let read =
            r#" {"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": 3} "#;
        assert_eq!(read_scores(read), Ok(scores([1, 2, 3, 4, 5])));
        for answer in [
            "",
            "3",
            "I think {\"ambiguity\": 1}",
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4}"#,
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": 6}"#,
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": 3.5}"#,
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": "3"}"#,
        ] {
            assert!(read_scores(answer).is_err(), "{answer}");
        }
    }
}
