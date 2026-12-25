//! What a scorer model is asked about a piece of work, whatever kind of model
//! it is.
//!
//! It gives five numbers from 1 to 5: how ambiguous, subtle, verifiable and
//! coupled the work is, and how large. The questions are data, a [`Wording`]
//! for each target, so that every form of request asks the same. The one for
//! planning is about the item's body, and the one for the implementation about
//! the approved plan with its reviews.

use rdm_kernel::Timestamp;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// The name of the target that is rated from an item's body.
pub const PLANNING: &str = "planning";
/// The name of the target that is rated from the approved plan.
pub const IMPLEMENTATION: &str = "implementation";

/// The longest input a model is shown unless it is told otherwise, in
/// characters, without the line that says what is missing.
pub const MAX_INPUT_CHARS: usize = 45_000;

/// How often the limit is halved for a text that the scorer still refuses for
/// its length.
pub const HALVINGS: u32 = 2;

/// The limits to try for a text, largest first: `longest`, halved up to
/// [`HALVINGS`] times.
pub fn limits(longest: usize) -> impl Iterator<Item = usize> {
    (0..=HALVINGS).map(move |n| longest >> n)
}

/// One of the five things that are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    /// The question.
    pub question: &'static str,
    /// What each score means, from 1 to 5.
    pub levels: [&'static str; 5],
}

/// Everything that is asked about an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wording {
    /// What is judged, and what the text is.
    pub opening: &'static str,
    /// The scales, in the order of
    /// [`Scores::NAMES`](super::formula::Scores::NAMES).
    pub scales: [Scale; 5],
}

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

/// The text of an input as a model gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The text. When a part is missing, the last line says so.
    pub text: String,
    /// Whether a part is missing.
    pub shortened: bool,
}

impl Input<'_> {
    /// An input for each target that shows nothing.
    #[must_use]
    pub fn empty() -> [Self; 2] {
        let reviews = Vec::new();
        [Self::Body(""), Self::Plan { plan: "", reviews }]
    }

    /// The name of the target it is for.
    #[must_use]
    pub fn target(&self) -> &'static str {
        match self {
            Self::Body(_) => PLANNING,
            Self::Plan { .. } => IMPLEMENTATION,
        }
    }

    /// What is asked about it.
    #[must_use]
    pub fn wording(&self) -> &'static Wording {
        match self {
            Self::Body(_) => &ABOUT_THE_BODY,
            Self::Plan { .. } => &ABOUT_THE_PLAN,
        }
    }

    /// Its text, with at most `limit` characters of it.
    #[must_use]
    pub fn shown(&self, limit: usize) -> Shown {
        let (text, missing) = match self {
            Self::Body(body) => shorten_body(body, limit),
            Self::Plan { plan, reviews } => shorten_plan(plan, &rounds(reviews), limit),
        };
        let shortened = missing.is_some();
        let missing = missing.map_or_else(String::new, |m| format!("\n[Shortened. Missing: {m}.]"));
        Shown {
            text: text + &missing,
            shortened,
        }
    }
}

/// The sha256 of `text`, in hexadecimal.
#[must_use]
pub fn sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A review round as it is shown. The fields are in the order in which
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

const ABOUT_THE_BODY: Wording = Wording {
    opening: "You judge one piece of software work before anybody has planned it. What matters is how easily a capable engineer who knows the code would settle on a wrong or incomplete approach, not how long the work takes. The text is the description of the work. Judge from it alone.",
    scales: [
        Scale {
            question: "Is the approach dictated, or does the planner have to design it? A long and detailed text usually means that more is settled, not that more is open.",
            levels: [
                "The text dictates the change, or one approach is plainly right.",
                "The approach is given, and only details are left to choose.",
                "There are real choices to make, but the text has made the main ones, or they stay inside one part.",
                "A main choice is left to the planner, though the text says what it must achieve and where.",
                "A choice that matters is left open: a goal without a way to get there, alternatives to choose from, a cause that nobody has found yet, or a few lines of text for a change that reaches far.",
            ],
        },
        Scale {
            question: "Could a sensible approach be wrong in a way that is easy to miss?",
            levels: [
                "A mistake would be plain to anybody who looks at the result.",
                "One or two special cases need care, and they are easy to think of.",
                "There are special cases that need care, and the text or common sense names them.",
                "There are special cases that the text does not name, and a mistake in one would show only later.",
                "Much can go wrong unnoticed: things that happen at the same time or arrive late, data that older versions wrote, trust and access, parsing, matching what another program does in cases the text does not list, or rules that several parts must all keep.",
            ],
        },
        Scale {
            question: "If the work were done wrong, would something say so? Here a high score is good.",
            levels: [
                "Hardly: only a person, a real device, a live service or a later run would show it, or the work is on instructions that nothing executes, or on the tests themselves.",
                "An automated check shows that something is there, but not whether it does the right thing.",
                "An automated check shows the main result, but not the special cases.",
                "Automated checks show the main result and most of the special cases that the text names.",
                "Surely: the text says case by case what is put in and what must come out, and an automated check shows it.",
            ],
        },
        Scale {
            question: "How many places must agree with each other, above all places that the text does not name? Places that a compiler or an existing test would point out do not count.",
            levels: [
                "Something is added beside what is there, or one place changes.",
                "Two or three places change together, and the text names them.",
                "Several known parts change together.",
                "Several parts change together, and the text does not name all of them.",
                "An interface, a default or a rule changes that others already rely on, or it is still open which part owns what.",
            ],
        },
        Scale {
            question: "How much work is it? This has nothing to do with how hard it is.",
            levels: [
                "A few edits.",
                "A small piece of work, one or two steps.",
                "An ordinary piece of work, several steps in one sitting.",
                "A long sitting with many steps.",
                "More than one sitting can hold, so that it is better divided.",
            ],
        },
    ],
};

const ABOUT_THE_PLAN: Wording = Wording {
    opening: "You judge one approved plan for software work before anybody carries it out. What matters is how likely a capable engineer who follows the plan is to deliver something with a fault that a careful reviewer would send back, not how long the work takes. The text is JSON with the plan and the reviews it went through, oldest first. Judge from it alone.

The reviews show how well the work is understood. A remark of substance is one that found a wrong statement about the existing code, a place or a case that the plan had missed, a design that would not have worked, or a check that could not fail. Where there were several, there are often more: judge what they concern as worse than the plan makes it look, also when the plan was mended afterwards. Remarks about wording or order do not count, and an approval without remarks is no proof that the work is easy.",
    scales: [
        Scale {
            question: "What does the plan leave to the implementer? What it has settled is no longer ambiguous, however difficult the choice was.",
            levels: [
                "The plan settles everything that matters.",
                "The design is settled, and only details are left to choose.",
                "The design is settled, but some steps give only a goal.",
                "A part of the design is left to the implementer, though the plan says what it must achieve.",
                "Something that matters is open: it has to be measured or found out first, there is an \"if that does not work\", or statements about existing code were assumed and not looked up.",
            ],
        },
        Scale {
            question: "Can code that follows the plan still be wrong in a way that is easy to miss?",
            levels: [
                "A mistake would be plain to anybody who looks at the result.",
                "One or two special cases need care, and the plan says how to treat them.",
                "There are special cases that need care, and the plan names them.",
                "There are special cases that the plan does not name, and a mistake in one would show only later.",
                "Much can go wrong unnoticed: matching what another program does in many special cases, positions or stored results that must stay right while the data under them changes, things that happen at the same time or arrive late, data that older versions wrote, trust and access, parsing, or rules that several parts must all keep.",
            ],
        },
        Scale {
            question: "If the code were wrong, would something say so? Here a high score is good.",
            levels: [
                "Hardly: the change is in how the program is built, installed or packaged, in scripts, instructions or documents, or in the tests themselves; or only a person or a real device can show the result.",
                "Automated tests run the code, but would pass for many wrong results.",
                "Automated tests run the main behaviour, but not the special cases.",
                "Automated tests run the main behaviour and most of the special cases.",
                "Surely: the plan names automated tests that run the real behaviour, the special cases included, and says what each must show.",
            ],
        },
        Scale {
            question: "How many places must change together or stay in agreement? Places that a compiler or an existing test would point out do not count.",
            levels: [
                "Something is added beside what is there, or one place changes.",
                "Two or three places change together, and the plan names them.",
                "Several parts change together, and the plan lists them.",
                "Many places must agree, and the plan lists them.",
                "Many places must agree, and the plan has not listed them all, or a missed one would go unnoticed.",
            ],
        },
        Scale {
            question: "How much work is it, in steps that an implementer has to carry out? This has nothing to do with how hard it is.",
            levels: [
                "A few edits.",
                "A small piece of work, one or two steps.",
                "An ordinary piece of work, several steps in one sitting.",
                "A long sitting with many steps.",
                "More than one sitting can hold, so that it is better divided.",
            ],
        },
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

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

    /// The input without the line about what is missing, and that line.
    fn shown(input: &Input<'_>, limit: usize) -> (String, Option<String>) {
        let shown = input.shown(limit);
        if !shown.shortened {
            return (shown.text, None);
        }
        let (text, missing) = shown.text.rsplit_once('\n').expect("a line of its own");
        (text.to_owned(), Some(missing.to_owned()))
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
            let plan = "Mend the gate.";
            shown(&Input::Plan { plan, reviews }, MAX_INPUT_CHARS)
        };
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
        assert_eq!(of(reviews.clone()), (want.clone(), None));
        let mut turned = reviews;
        turned.reverse();
        assert_eq!(of(turned), (want, None));
    }

    #[test]
    fn a_body_within_the_limit_is_whole_and_a_longer_one_loses_its_end() {
        // Characters are counted, not bytes.
        let body = "é".repeat(100);
        assert_eq!(shown(&Input::Body(&body), 100), (body.clone(), None));
        let (text, missing) = shown(&Input::Body(&body), 60);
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
            let (json, missing) = shown(&input, limit);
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
        let (json, missing) = shown(&input, 1_500);
        assert!(json.contains("Mend the gate."));
        assert_eq!(
            missing.as_deref(),
            Some("[Shortened. Missing: the 4 oldest of 6 reviews.]")
        );
    }

    #[test]
    fn the_limit_is_halved_twice() {
        let tried: Vec<usize> = limits(MAX_INPUT_CHARS).collect();
        assert_eq!(tried, [45_000, 22_500, 11_250]);
    }
}
