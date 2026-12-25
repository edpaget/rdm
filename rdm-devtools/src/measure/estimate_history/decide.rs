//! The request to a decision model: the text, and one question for each scale
//! with a text for each of its levels. It is Ollama's `POST /v1/systemone`.
//!
//! The model does not write an answer. For each question it says how probable
//! it holds each level, and the score is their mean, which is rarely a whole
//! number. The endpoint takes no settings: the context is the one in the
//! model's own parameters.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::formula::{Score, Scores};
use super::local_scorer::{Answer, NoAnswer, RequestForm, exceeds_the_context};
use super::scorer::{Input, Scale};

/// The form of a decision model's request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Decide;

/// The text and the questions. Their JSON is what is hashed as the prompt.
#[derive(Serialize)]
struct Asked<'a> {
    state: &'a str,
    questions: Questions,
}

/// The questions in the order of the scales, which some models heed. A JSON
/// map would sort them.
#[derive(Serialize)]
struct Questions {
    ambiguity: Question,
    subtlety: Question,
    verification: Question,
    coupling: Question,
    size: Question,
}

#[derive(Serialize)]
struct Question {
    r#type: &'static str,
    instructions: String,
    criteria: [&'static str; 5],
}

#[derive(Deserialize)]
struct Decided {
    answers: BTreeMap<String, Decision>,
    #[serde(default)]
    usage: Usage,
}

#[derive(Deserialize)]
struct Decision {
    score: f64,
}

#[derive(Default, Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

impl RequestForm for Decide {
    fn path(&self) -> &'static str {
        "v1/systemone"
    }

    fn prompt(&self, input: &Input<'_>, limit: usize) -> String {
        let wording = input.wording();
        let question = |scale: &Scale| Question {
            r#type: "score",
            instructions: format!("{}\n\n{}", wording.opening, scale.question),
            criteria: scale.levels,
        };
        let [ambiguity, subtlety, verification, coupling, size] = &wording.scales;
        serde_json::to_string(&Asked {
            state: &input.shown(limit).text,
            questions: Questions {
                ambiguity: question(ambiguity),
                subtlety: question(subtlety),
                verification: question(verification),
                coupling: question(coupling),
                size: question(size),
            },
        })
        .expect("strings and lists of them always have a JSON form")
    }

    fn body(&self, model: &str, prompt: &str) -> String {
        // The prompt is an object already, so the model goes in front of its
        // fields, and what was hashed is sent as it is.
        let fields = prompt.strip_prefix('{').unwrap_or(prompt);
        format!("{{\"model\":{},{fields}", serde_json::Value::from(model))
    }

    fn settings(&self) -> String {
        "{}".to_owned()
    }

    fn num_ctx(&self) -> Option<u32> {
        None
    }

    fn seed(&self) -> Option<u64> {
        None
    }

    /// Text and questions together have a limit in bytes, and the text one in
    /// tokens. MLX words the second differently from llama.cpp.
    fn too_long(&self, status: u16, message: &str) -> bool {
        let limited = message.contains("tokens") && message.contains("limit is");
        status == 413 || status == 400 && (limited || exceeds_the_context(message))
    }

    fn read(&self, answer: &[u8]) -> Result<Answer, NoAnswer> {
        let decided: Decided =
            serde_json::from_slice(answer).map_err(|_| NoAnswer::NotUnderstood)?;
        // The levels count from 0, and the scores from 1.
        let score = |name: &str| {
            let decision = decided
                .answers
                .get(name)
                .ok_or_else(|| NoAnswer::NoScores(format!("there is no answer about {name}")))?;
            Score::try_from(decision.score + 1.0)
                .map_err(|e| NoAnswer::NoScores(format!("{name}: {e}")))
        };
        Ok(Answer {
            scores: Scores {
                ambiguity: score("ambiguity")?,
                subtlety: score("subtlety")?,
                verification: score("verification")?,
                coupling: score("coupling")?,
                size: score("size")?,
            },
            input_tokens: decided.usage.input_tokens,
            output_tokens: decided.usage.output_tokens,
        })
    }

    fn unload_after_answer(&self, _runner: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::formula::tests::tenths;
    use serde_json::{Value, json};

    fn answers(edit: impl Fn(&mut Value)) -> Vec<u8> {
        let level = |score: f64| json!({"type": "score", "score": score});
        let mut answer = json!({
            "answers": {
                "ambiguity": level(0.0),
                "coupling": level(2.5),
                "size": level(4.0),
                "subtlety": level(1.0),
                "verification": level(1.7),
            },
            "usage": {"input_tokens": 900, "output_tokens": 0},
        });
        edit(&mut answer);
        answer.to_string().into_bytes()
    }

    #[test]
    fn a_level_counts_from_0_and_a_score_from_1() {
        let read = Decide.read(&answers(|_| ())).expect("scores");
        assert_eq!(read.scores, tenths([10, 20, 27, 35, 50]));
        assert_eq!((read.input_tokens, read.output_tokens), (900, 0));
    }

    #[test]
    fn a_question_without_an_answer_or_out_of_range_gives_no_scores() {
        let refused = |edit: &dyn Fn(&mut Value)| match Decide.read(&answers(edit)) {
            Err(NoAnswer::NoScores(why)) => why,
            other => panic!("{other:?}"),
        };
        let missing = refused(&|a| {
            a["answers"]
                .as_object_mut()
                .expect("answers")
                .remove("size");
        });
        assert!(missing.contains("no answer about size"), "{missing}");
        for score in [-0.2, 4.2] {
            let why = refused(&|a| a["answers"]["subtlety"]["score"] = json!(score));
            assert!(why.contains("subtlety"), "{why}");
        }
        assert_eq!(
            Decide.read(b"{\"answers\": 3}").expect_err("no answer"),
            NoAnswer::NotUnderstood
        );
    }
}
