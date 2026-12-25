//! What a scorer model is asked, and how its answer is read.
//!
//! It gives five whole numbers from 1 to 5: how ambiguous, subtle, verifiable
//! and coupled a piece of work is, and how large. There is one prompt for each
//! target. The one for planning shows the item's body, and the one for the
//! implementation the approved plan with its reviews.
//!
//! The fixed text stands first, so that a server that keeps what it has read
//! can use it again for the next item.

use std::collections::BTreeMap;

use rdm_kernel::Timestamp;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::formula::Scores;

/// The name of the target that is rated from an item's body.
pub const PLANNING: &str = "planning";
/// The name of the target that is rated from the approved plan.
pub const IMPLEMENTATION: &str = "implementation";

/// The longest input a prompt shows, in characters, without the line that says
/// what is missing.
pub const MAX_INPUT_CHARS: usize = 45_000;

/// How often the limit is halved for a text whose prompt the scorer still
/// refuses for its length.
pub const HALVINGS: u32 = 2;

/// A review of a plan, submitted or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    /// Its id.
    pub id: String,
    /// When it was submitted; `None` for a draft.
    pub submitted: Option<Timestamp>,
    /// Its verdict, if it has one.
    pub verdict: Option<String>,
    /// Its summary.
    pub summary: String,
    /// The text of each comment.
    pub comments: Vec<String>,
}

/// What a scorer is shown of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input<'a> {
    /// The item's body, for planning.
    Body(&'a str),
    /// The approved plan, for the implementation.
    Plan {
        /// Its text.
        plan: &'a str,
        /// Every review of it, in any order.
        reviews: Vec<Review>,
    },
}

/// A prompt for one input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// The whole text.
    pub text: String,
    /// Whether a part of the input is missing.
    pub shortened: bool,
}

impl Input<'_> {
    /// The prompt, with at most `limit` characters of input.
    #[must_use]
    pub fn prompt(&self, limit: usize) -> Prompt {
        let (instructions, begin, (text, missing), end) = match self {
            Self::Body(body) => (
                FROM_BODY,
                "--- DESCRIPTION ---",
                shorten_body(body, limit),
                "--- END OF DESCRIPTION ---",
            ),
            Self::Plan { plan, reviews } => (
                FROM_PLAN,
                "--- PLAN AND REVIEWS ---",
                shorten_plan(plan, &rounds(reviews), limit),
                "--- END OF PLAN AND REVIEWS ---",
            ),
        };
        let shortened = missing.is_some();
        let missing = missing.map_or_else(String::new, |m| format!("\n[Shortened. Missing: {m}.]"));
        Prompt {
            text: format!(
                "{instructions}\n{begin}\n{text}{missing}\n{end}\n\nGive the five numbers for the text above, as JSON.\n"
            ),
            shortened,
        }
    }

    /// The limits to try, largest first: [`MAX_INPUT_CHARS`], halved up to
    /// [`HALVINGS`] times.
    pub fn limits() -> impl Iterator<Item = usize> {
        (0..=HALVINGS).map(|n| MAX_INPUT_CHARS >> n)
    }
}

/// The hash of each target's prompt without an item in it, by the target's
/// name.
#[must_use]
pub fn prompt_hashes() -> BTreeMap<String, String> {
    let empty = Input::Plan {
        plan: "",
        reviews: Vec::new(),
    };
    [(PLANNING, Input::Body("")), (IMPLEMENTATION, empty)]
        .map(|(target, input)| {
            let hash = sha256(&input.prompt(MAX_INPUT_CHARS).text);
            (target.to_owned(), hash)
        })
        .into()
}

/// The sha256 of `text`, in hexadecimal.
#[must_use]
pub fn sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads the answer to a prompt.
///
/// # Errors
///
/// When it is not the JSON of [`Scores`]. An answer without one of them, or
/// with one that is not a whole number from 1 to 5, is no answer.
pub fn read_answer(answer: &str) -> Result<Scores, String> {
    serde_json::from_str(answer.trim()).map_err(|e| e.to_string())
}

/// A review round as the prompt shows it. The fields are in the order in which
/// they are written.
#[derive(Serialize)]
struct Round<'a> {
    comments: &'a [String],
    summary: &'a str,
    verdict: &'a str,
}

/// The rounds that count, oldest first: the reviews that were submitted with a
/// verdict, by time and then id. A draft says nothing yet.
fn rounds(reviews: &[Review]) -> Vec<Round<'_>> {
    let mut submitted: Vec<(Timestamp, &str, Round<'_>)> = reviews
        .iter()
        .filter_map(|r| {
            let round = Round {
                comments: &r.comments,
                summary: &r.summary,
                verdict: r.verdict.as_deref()?,
            };
            Some((r.submitted?, r.id.as_str(), round))
        })
        .collect();
    submitted.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    submitted.into_iter().map(|(_, _, round)| round).collect()
}

fn render(plan: &str, reviews: &[Round<'_>]) -> String {
    #[derive(Serialize)]
    struct Shown<'a> {
        plan: &'a str,
        reviews: &'a [Round<'a>],
    }
    serde_json::to_string_pretty(&Shown { plan, reviews })
        .expect("strings and lists of them always have a JSON form")
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// The first `n` characters of `text`.
fn first(text: &str, n: usize) -> &str {
    text.char_indices()
        .nth(n)
        .map_or(text, |(end, _)| &text[..end])
}

/// `body` within `limit` characters, and what is missing.
fn shorten_body(body: &str, limit: usize) -> (String, Option<String>) {
    let shown = first(body, limit);
    let missing = chars(&body[shown.len()..]);
    let missing =
        (missing > 0).then(|| format!("the last {missing} characters of the description"));
    (shown.to_owned(), missing)
}

/// The plan and its reviews as JSON within `limit` characters, and what is
/// missing.
///
/// When they are too long, the reviews get at most half of the limit: whole
/// rounds, the newest kept, because they judge the text that stands now. The
/// plan gets the rest and loses its end.
fn shorten_plan(plan: &str, rounds: &[Round<'_>], limit: usize) -> (String, Option<String>) {
    let whole = render(plan, rounds);
    if chars(&whole) <= limit {
        return (whole, None);
    }
    let alone = |from: usize| chars(&render("", &rounds[from..]));
    let frame = alone(rounds.len());
    let mut from = rounds.len();
    while from > 0 && alone(from - 1) - frame <= limit / 2 {
        from -= 1;
    }
    let room = limit.saturating_sub(alone(from));
    let mut used = 0;
    let fits = plan
        .chars()
        .take_while(|c| {
            used += written_length(*c);
            used <= room
        })
        .count();
    let shown = first(plan, fits);
    let mut missing = Vec::new();
    match chars(&plan[shown.len()..]) {
        0 => {}
        n => missing.push(format!("the last {n} characters of the plan")),
    }
    if from > 0 {
        missing.push(format!("the {from} oldest of {} reviews", rounds.len()));
    }
    (render(shown, &rounds[from..]), Some(missing.join(" and ")))
}

/// How many characters `c` takes in a JSON string.
fn written_length(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        _ => 1,
    }
}

const FROM_BODY: &str = r#"You judge one piece of software work before anybody has planned it. What matters is how easily a capable
engineer who knows the code would settle on a wrong or incomplete approach, not how long the work takes.

You give five whole numbers from 1 to 5. Judge from the text alone, and judge each number by itself. For each
one it is said what 1, 3 and 5 mean; 2 and 4 lie between them. Use the whole scale: 3 is not a safe middle.

ambiguity: is the approach dictated, or does the planner have to design it? A long and detailed text usually
means that more is settled, not that more is open.
  1: the text dictates the change, or one approach is plainly right.
  3: there are real choices to make, but the text has made the main ones, or they stay inside one part.
  5: a choice that matters is left open: a goal without a way to get there, alternatives to choose from, a cause
     that nobody has found yet, or a few lines of text for a change that reaches far.

subtlety: could a sensible approach be wrong in a way that is easy to miss?
  1: a mistake would be plain to anybody who looks at the result.
  3: there are special cases that need care, and the text or common sense names them.
  5: much can go wrong unnoticed: things that happen at the same time or arrive late, data that older versions
     wrote, trust and access, parsing, matching what another program does in cases the text does not list, or
     rules that several parts must all keep.

verification: if the work were done wrong, would something say so? Here a high number is good.
  1: hardly: only a person, a real device, a live service or a later run would show it, or the work is on
     instructions that nothing executes, or on the tests themselves.
  3: an automated check shows the main result, but not the special cases.
  5: surely: the text says case by case what is put in and what must come out, and an automated check shows it.

coupling: how many places must agree with each other, above all places that the text does not name? Places that a
compiler or an existing test would point out do not count.
  1: something is added beside what is there, or one place changes.
  3: several known parts change together.
  5: an interface, a default or a rule changes that others already rely on, or it is still open which part owns
     what.

size: how much work is it? This number has nothing to do with the other four, and must not raise them.
  1: a few edits.
  3: an ordinary piece of work, several steps in one sitting.
  5: more than one sitting can hold, so that it is better divided.

Answer with JSON only, in this form:
{ "ambiguity": 1-5, "subtlety": 1-5, "verification": 1-5, "coupling": 1-5, "size": 1-5 }

The description of the work stands between the two marker lines.
"#;

const FROM_PLAN: &str = r#"You judge one approved plan for software work before anybody carries it out. What matters is how likely a capable
engineer who follows the plan is to deliver something with a fault that a careful reviewer would send back, not
how long the work takes.

You give five whole numbers from 1 to 5. Judge from the text alone, and judge each number by itself. For each
one it is said what 1, 3 and 5 mean; 2 and 4 lie between them. Use the whole scale: 3 is not a safe middle.

ambiguity: what does the plan leave to the implementer? What it has settled is no longer ambiguous, however
difficult the choice was.
  1: the plan settles everything that matters.
  3: the design is settled, but some steps give only a goal.
  5: something that matters is open: it has to be measured or found out first, there is an "if that does not work",
     or statements about existing code were assumed and not looked up.

subtlety: can code that follows the plan still be wrong in a way that is easy to miss?
  1: a mistake would be plain to anybody who looks at the result.
  3: there are special cases that need care, and the plan names them.
  5: much can go wrong unnoticed: matching what another program does in many special cases, positions or stored
     results that must stay right while the data under them changes, things that happen at the same time or
     arrive late, data that older versions wrote, trust and access, parsing, or rules that several parts must
     all keep.

verification: if the code were wrong, would something say so? Here a high number is good.
  1: hardly: the change is in how the program is built, installed or packaged, in scripts, instructions or
     documents, or in the tests themselves; or only a person or a real device can show the result.
  3: automated tests run the main behaviour, but not the special cases.
  5: surely: the plan names automated tests that run the real behaviour, the special cases included, and says
     what each must show.

coupling: how many places must change together or stay in agreement? Places that a compiler or an existing test
would point out do not count.
  1: something is added beside what is there, or one place changes.
  3: several parts change together, and the plan lists them.
  5: many places must agree, and the plan has not listed them all, or a missed one would go unnoticed.

size: how much work is it, in steps that an implementer has to carry out? This number has nothing to do with the
other four, and must not raise them.
  1: a few edits.
  3: an ordinary piece of work, several steps in one sitting.
  5: more than one sitting can hold, so that it is better divided.

The reviews show how well the work is understood. A remark of substance is one that found a wrong statement about
the existing code, a place or a case that the plan had missed, a design that would not have worked, or a check that
could not fail. Where there were several, there are often more: raise the number that they concern, also when the
plan was mended afterwards. Remarks about wording or order do not count, and an approval without remarks is no
proof that the work is easy.

Answer with JSON only, in this form:
{ "ambiguity": 1-5, "subtlety": 1-5, "verification": 1-5, "coupling": 1-5, "size": 1-5 }

Between the two marker lines stands JSON with the plan and with the reviews it went through, oldest first.
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::formula::tests::scores;

    fn review(id: &str, hour: u32, verdict: Option<&str>, summary: &str) -> Review {
        Review {
            id: id.to_owned(),
            submitted: Some(
                format!("2026-10-01T{hour:02}:00:00Z")
                    .parse()
                    .expect("a time"),
            ),
            verdict: verdict.map(str::to_owned),
            summary: summary.to_owned(),
            comments: vec![format!("A comment of {id}.")],
        }
    }

    /// What stands between the marker lines: the input, and the line about
    /// what is missing.
    fn shown(prompt: &Prompt) -> (String, Option<String>) {
        let mut lines: Vec<&str> = prompt.text.lines().collect();
        let marker = |l: &&str| l.starts_with("--- ");
        let begin = lines.iter().position(marker).expect("a marker");
        let end = lines.iter().rposition(marker).expect("a marker");
        lines.truncate(end);
        lines.drain(..=begin);
        let missing = lines
            .last()
            .filter(|l| l.starts_with("[Shortened."))
            .map(|l| (*l).to_owned());
        if missing.is_some() {
            lines.pop();
        }
        assert_eq!(missing.is_some(), prompt.shortened);
        (lines.join("\n"), missing)
    }

    #[test]
    fn the_fixed_text_comes_first_and_is_the_same_for_every_item() {
        let of = |body| Input::Body(body).prompt(MAX_INPUT_CHARS).text;
        let (one, other) = (of("Paint the shed."), of("Mend the gate."));
        let same = one.bytes().zip(other.bytes()).take_while(|(a, b)| a == b);
        assert!(same.count() > 2_000);
        let hashes = prompt_hashes();
        assert_eq!(hashes[PLANNING], sha256(&of("")));
        assert_ne!(hashes[PLANNING], hashes[IMPLEMENTATION]);
    }

    #[test]
    fn the_reviews_that_count_are_shown_oldest_first_whatever_their_order() {
        let reviews = vec![
            review("b", 9, Some("approve"), "Good now."),
            review("late", 23, None, "No verdict yet."),
            review("c", 8, Some("comment"), "The same hour, a later id."),
            Review {
                submitted: None,
                ..review("draft", 1, Some("approve"), "Never sent.")
            },
            review("a", 8, Some("request-changes"), "Say \"which\" gate."),
        ];
        let of = |reviews: Vec<Review>| {
            Input::Plan {
                plan: "Mend the gate.",
                reviews,
            }
            .prompt(MAX_INPUT_CHARS)
        };
        let prompt = of(reviews.clone());
        let round = |comment: &str, summary: &str, verdict: &str| {
            format!(
                "    {{\n      \"comments\": [\n        \"A comment of {comment}.\"\n      ],\n      \"summary\": \"{summary}\",\n      \"verdict\": \"{verdict}\"\n    }}"
            )
        };
        let rounds = [
            round("a", "Say \\\"which\\\" gate.", "request-changes"),
            round("c", "The same hour, a later id.", "comment"),
            round("b", "Good now.", "approve"),
        ];
        let want = format!(
            "{{\n  \"plan\": \"Mend the gate.\",\n  \"reviews\": [\n{}\n  ]\n}}",
            rounds.join(",\n")
        );
        assert_eq!(shown(&prompt), (want, None));
        let mut turned = reviews;
        turned.reverse();
        assert_eq!(of(turned), prompt);
    }

    #[test]
    fn a_body_within_the_limit_is_whole_and_a_longer_one_loses_its_end() {
        // Characters are counted, not bytes.
        let body = "é".repeat(100);
        assert_eq!(shown(&Input::Body(&body).prompt(100)), (body.clone(), None));
        let (text, missing) = shown(&Input::Body(&body).prompt(60));
        assert_eq!(text, "é".repeat(60));
        assert_eq!(
            missing.as_deref(),
            Some("[Shortened. Missing: the last 40 characters of the description.]")
        );
    }

    #[test]
    fn a_long_plan_and_its_oldest_reviews_make_room_for_the_newest() {
        let plan = "Say \"mend\"\n\tthe gate\u{1}. ".repeat(100);
        let reviews: Vec<Review> = (1..=6)
            .map(|n| review(&format!("r{n}"), n, Some("approve"), &"x".repeat(200)))
            .collect();
        let at = |limit: usize| {
            let input = Input::Plan {
                plan: &plan,
                reviews: reviews.clone(),
            };
            let (json, missing) = shown(&input.prompt(limit));
            assert!(chars(&json) <= limit, "{} of {limit}", chars(&json));
            let value: serde_json::Value = serde_json::from_str(&json).expect("still JSON");
            let kept = value["plan"].as_str().expect("a plan").to_owned();
            assert!(plan.starts_with(&kept));
            let rounds: Vec<String> = value["reviews"]
                .as_array()
                .expect("reviews")
                .iter()
                .map(|r| r["comments"][0].as_str().expect("a comment").to_owned())
                .collect();
            (chars(&json), chars(&kept), rounds.join(" "), missing)
        };
        let (length, kept, rounds, missing) = at(2_000);
        // The reviews take 325 characters each, so three fit into 1,000.
        assert_eq!(rounds, "A comment of r4. A comment of r5. A comment of r6.");
        assert!(length > 2_000 - 6, "the plan fills the rest: {length}");
        let lost = chars(&plan) - kept;
        assert_eq!(
            missing,
            Some(format!(
                "[Shortened. Missing: the last {lost} characters of the plan and the 3 oldest of 6 reviews.]"
            ))
        );
        // No room for a whole round: the plan gets it all.
        let (length, _, rounds, missing) = at(400);
        assert_eq!(rounds, "");
        assert!(length > 400 - 6, "{length}");
        assert!(missing.is_some_and(|m| m.ends_with("and the 6 oldest of 6 reviews.]")));
    }

    #[test]
    fn a_short_plan_with_long_reviews_loses_reviews_only() {
        let reviews: Vec<Review> = (1..=6)
            .map(|n| review(&format!("r{n}"), n, Some("approve"), &"x".repeat(200)))
            .collect();
        let input = Input::Plan {
            plan: "Mend the gate.",
            reviews,
        };
        let (json, missing) = shown(&input.prompt(1_500));
        assert!(json.contains("Mend the gate."));
        assert_eq!(
            missing.as_deref(),
            Some("[Shortened. Missing: the 4 oldest of 6 reviews.]")
        );
    }

    #[test]
    fn the_limit_is_halved_twice() {
        let limits: Vec<usize> = Input::limits().collect();
        assert_eq!(limits, [45_000, 22_500, 11_250]);
    }

    #[test]
    fn an_answer_is_five_whole_numbers_and_is_never_mended() {
        let read =
            r#" {"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": 3} "#;
        assert_eq!(read_answer(read), Ok(scores([1, 2, 3, 4, 5])));
        for answer in [
            "",
            "3",
            "I think {\"ambiguity\": 1}",
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4}"#,
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": 6}"#,
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": 3.5}"#,
            r#"{"subtlety": 2, "ambiguity": 1, "size": 5, "coupling": 4, "verification": "3"}"#,
        ] {
            assert!(read_answer(answer).is_err(), "{answer}");
        }
    }
}
