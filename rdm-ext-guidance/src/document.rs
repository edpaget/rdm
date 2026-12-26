//! A guidance document: markdown with frontmatter saying what kind of rule
//! it holds, when it applies and to whom, and headings that name the rules.
//!
//! [`parse`] reads one and reports everything wrong with it at once;
//! [`duplicate_anchors`] checks a set of them; [`fallback`] is the one
//! document a repository without guidance has.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use rdm_core::model::ParseError;
use rdm_host::Warning;
use rdm_kernel::frontmatter::read_typed_with_entries;
use rdm_kernel::markdown::{lines_before, split_frontmatter};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::KIT;
use crate::scope::Scope;

/// Defines an enum of named values: its `ALL`, `Display`, and a `FromStr`
/// whose error lists every valid value.
macro_rules! vocabulary {
    (
        $(#[$meta:meta])*
        $name:ident, $what:literal { $($(#[$doc:meta])* $variant:ident => $text:literal,)+ }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$doc])* $variant,)+
        }

        impl $name {
            /// Every value, in the order they are listed.
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            /// The value as it is written.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = ParseError;

            /// # Errors
            ///
            /// Returns [`ParseError`], naming every valid value, when `s` is
            /// none of them.
            fn from_str(s: &str) -> Result<$name, ParseError> {
                $name::ALL
                    .iter()
                    .copied()
                    .find(|value| value.as_str() == s)
                    .ok_or_else(|| {
                        let valid: Vec<&str> =
                            $name::ALL.iter().map(|value| value.as_str()).collect();
                        ParseError::new($what, s, valid.join(", "))
                    })
            }
        }
    };
}

vocabulary! {
    /// What a guidance document holds.
    Kind, "kind" {
        /// Rules about the system's structure.
        Architecture => "architecture",
        /// Rules about how work is done.
        Practice => "practice",
        /// Facts a reader must accept, rather than rules to follow.
        Premise => "premise",
    }
}

vocabulary! {
    /// When a guidance document applies.
    Stage, "stage" {
        /// While work is planned.
        Plan => "plan",
        /// While it is implemented.
        Implement => "implement",
        /// While it is reviewed.
        Review => "review",
    }
}

vocabulary! {
    /// A reviewer a guidance document is routed to: the reviewers of a code
    /// review, then those of a plan review.
    ///
    /// The code review's follow-up reviewer is not one. It takes every
    /// review-stage document matching the paths, which is a selection with
    /// no reviewer.
    Reviewer, "reviewer" {
        /// Code: the acceptance criteria.
        Ac => "ac",
        /// Code: correctness.
        Correctness => "correctness",
        /// Code: tests.
        Tests => "tests",
        /// Code: architecture.
        Architecture => "architecture",
        /// Code: public API documentation.
        ApiDocs => "api-docs",
        /// Code: the changelog.
        Changelog => "changelog",
        /// Code: security.
        Security => "security",
        /// Plan: its scope.
        Scope => "scope",
        /// Plan: how completely it specifies the work.
        Specification => "specification",
        /// Plan: its acceptance criteria.
        AcceptanceCriteria => "acceptance-criteria",
        /// Plan: whether it does what was asked.
        IntentAlignment => "intent-alignment",
        /// Plan: the code change it describes.
        CodeChange => "code-change",
        /// Plan: what a follow-up review confirms.
        Confirmation => "confirmation",
        /// Plan: how it fits the architecture.
        ArchitecturalFit => "architectural-fit",
    }
}

/// A rule a document names, which a reader can cite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// Its ID (`TDD-1`).
    pub id: String,
    /// Its title.
    pub title: String,
}

/// One guidance document, checked.
#[derive(Debug, Clone)]
pub struct GuidanceDocument {
    /// Where it is, from the source repository's root.
    pub path: String,
    /// Its title.
    pub title: String,
    /// What it holds.
    pub kind: Kind,
    /// Whether it states whom the project trusts. Such a document is a
    /// premise for every reviewer and path, at least while work is planned
    /// and reviewed.
    pub trust_model: bool,
    /// The stages it applies to, in the order [`Stage::ALL`] lists them.
    pub stages: Vec<Stage>,
    /// The paths it applies to; the whole repository when `None`.
    pub scope: Option<Scope>,
    /// The reviewers it is routed to, in the order [`Reviewer::ALL`] lists
    /// them.
    pub reviewers: Vec<Reviewer>,
    /// The rules it names, in the order they appear.
    pub anchors: Vec<Anchor>,
    /// Its text after the frontmatter.
    pub body: String,
}

/// One thing wrong with a file that should be a guidance document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The file.
    pub path: String,
    /// What is wrong, and what to do about it.
    pub message: String,
}

impl Problem {
    /// Problem `message` with the file at `path`.
    #[must_use]
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Problem {
        Problem {
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// A document [`parse`] read, with what it warns about.
#[derive(Debug, Clone)]
pub struct Parsed {
    /// The document.
    pub document: GuidanceDocument,
    /// Keys rdm does not know, and headings that look like an anchor and are
    /// not one.
    pub warnings: Vec<Warning>,
}

/// The frontmatter as written, before its values are checked: an unknown
/// value is read too, so it is reported by this crate, with its file, and not
/// by the YAML reader.
#[derive(Deserialize)]
struct Frontmatter {
    title: Option<String>,
    kind: Option<String>,
    trust_model: Option<Flag>,
    stages: Option<Vec<String>>,
    scope: Option<Vec<String>>,
    reviewers: Option<Vec<String>>,
}

/// A value that should be `true` or `false`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Flag {
    Set(bool),
    Invalid(IgnoredAny),
}

/// The keys of [`Frontmatter`].
const KNOWN_KEYS: &[&str] = &[
    "title",
    "kind",
    "trust_model",
    "stages",
    "scope",
    "reviewers",
];

/// `bytes` as the text of the file at `path`.
///
/// # Errors
///
/// A [`Problem`] naming the file when `bytes` are not UTF-8.
pub fn decode(path: &str, bytes: Vec<u8>) -> Result<String, Problem> {
    String::from_utf8(bytes).map_err(|_| Problem::new(path, "is not UTF-8 text — save it as UTF-8"))
}

/// `values` parsed as `T`, each value once and in `T`'s own order. Pushes a
/// problem for each unknown value and for an empty list.
fn values<T: FromStr<Err = ParseError> + Ord>(
    path: &str,
    key: &str,
    values: &[String],
    problems: &mut Vec<Problem>,
) -> Vec<T> {
    if values.is_empty() {
        problems.push(empty_list(path, key));
    }
    let mut parsed = BTreeSet::new();
    for value in values {
        match value.trim().parse::<T>() {
            Ok(value) => {
                parsed.insert(value);
            }
            Err(err) => problems.push(Problem::new(path, format!("`{key}`: {err}"))),
        }
    }
    parsed.into_iter().collect()
}

/// The problem of key `key` holding an empty list, which would mean the
/// document never applies.
fn empty_list(path: &str, key: &str) -> Problem {
    let omit = match key {
        "scope" => "omit the key to apply it to the whole repository",
        "reviewers" => "omit the key for the default reviewers",
        _ => "name at least one of plan, implement, review",
    };
    Problem::new(
        path,
        format!("`{key}` is an empty list, so the document would never apply — {omit}"),
    )
}

/// The reviewers a document of kind `kind` naming none is routed to: a
/// premise to every one, a rule to the two that judge architecture.
fn default_reviewers(kind: Kind) -> Vec<Reviewer> {
    match kind {
        Kind::Premise => Reviewer::ALL.to_vec(),
        Kind::Architecture | Kind::Practice => {
            vec![Reviewer::Architecture, Reviewer::ArchitecturalFit]
        }
    }
}

/// Reads `text`, the guidance document at `path`.
///
/// # Errors
///
/// Every [`Problem`] found, so an author fixes them in one pass: no
/// frontmatter, or frontmatter that does not parse; a missing or blank
/// `title`, `kind` or `stages`; an unknown kind, stage or reviewer; an empty
/// list; a scope pattern that cannot match; an anchor used twice; a
/// `trust_model` that is neither `true` nor `false`, or that is `true` in a
/// document that is no premise, leaves out the stage plan or review, or has a
/// `scope` or `reviewers`.
///
/// # Examples
///
/// ```
/// use rdm_ext_guidance::document::{Kind, Reviewer, Stage, parse};
///
/// let parsed = parse(
///     "docs/guidance/testing.md",
///     "---\ntitle: Testing\nkind: practice\nstages: [implement, review]\n---\n\
///      \n### TDD-1 — Write the failing test first\n",
/// )
/// .unwrap();
/// let document = parsed.document;
/// assert_eq!(document.kind, Kind::Practice);
/// assert_eq!(document.stages, [Stage::Implement, Stage::Review]);
/// assert_eq!(
///     document.reviewers,
///     [Reviewer::Architecture, Reviewer::ArchitecturalFit]
/// );
/// assert_eq!(document.anchors[0].id, "TDD-1");
/// ```
pub fn parse(path: &str, text: &str) -> Result<Parsed, Vec<Problem>> {
    let Ok((yaml, body)) = split_frontmatter(text) else {
        return Err(vec![Problem::new(
            path,
            "has no frontmatter — add a `---` block with `title`, `kind` and `stages`, or move \
             the file out of the guidance location",
        )]);
    };
    let (raw, entries) = read_typed_with_entries::<Frontmatter>(yaml).map_err(|err| {
        vec![Problem::new(
            path,
            format!(
                "its frontmatter cannot be read: {}",
                err.after_lines(lines_before(text, yaml))
            ),
        )]
    })?;

    let mut problems = Vec::new();
    let present = |value: Option<String>| {
        value
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    let title = present(raw.title);
    if title.is_none() {
        problems.push(Problem::new(path, "`title` is missing or blank"));
    }
    let kind = match present(raw.kind) {
        None => {
            problems.push(Problem::new(
                path,
                "`kind` is missing or blank (expected architecture, practice, premise)",
            ));
            None
        }
        Some(kind) => kind
            .parse::<Kind>()
            .map_err(|err| problems.push(Problem::new(path, format!("`kind`: {err}"))))
            .ok(),
    };
    let stages = match raw.stages {
        None => {
            problems.push(Problem::new(
                path,
                "`stages` is missing (expected a list of plan, implement, review)",
            ));
            Vec::new()
        }
        Some(stages) => values(path, "stages", &stages, &mut problems),
    };
    let trust_model = match raw.trust_model {
        None | Some(Flag::Set(false)) => false,
        Some(Flag::Invalid(_)) => {
            problems.push(Problem::new(
                path,
                "`trust_model` is not a boolean (expected true, false)",
            ));
            false
        }
        Some(Flag::Set(true)) => {
            // Implements docs/specs/review/guidance-documents.md#trust-model:
            // every reviewer has to receive the document, and a review sees
            // only that the project has one.
            let mut refuse = |reason: &str| {
                problems.push(Problem::new(path, format!("`trust_model: true` {reason}")));
            };
            if kind.is_some_and(|kind| kind != Kind::Premise) {
                refuse("needs `kind: premise` — change the kind, or remove `trust_model`");
            }
            for stage in [Stage::Plan, Stage::Review] {
                if !stages.is_empty() && !stages.contains(&stage) {
                    refuse(&format!(
                        "needs the stage {stage} — add {stage} to `stages`"
                    ));
                }
            }
            if raw.scope.is_some() {
                refuse("applies to the whole repository — remove `scope`");
            }
            if raw.reviewers.is_some() {
                refuse("is for every reviewer — remove `reviewers`");
            }
            true
        }
    };
    let reviewers = raw
        .reviewers
        .map(|reviewers| values(path, "reviewers", &reviewers, &mut problems));
    let scope = raw.scope.and_then(|patterns| {
        if patterns.is_empty() {
            problems.push(empty_list(path, "scope"));
            return None;
        }
        Scope::new(patterns)
            .map_err(|refused| {
                problems.extend(refused.into_iter().map(|err| {
                    Problem::new(
                        path,
                        format!("`scope` pattern `{}` {}", err.pattern, err.reason),
                    )
                }));
            })
            .ok()
    });

    let mut warnings: Vec<Warning> = entries
        .iter()
        .filter(|entry| !KNOWN_KEYS.contains(&entry.key()))
        .map(|entry| {
            KIT.warning(
                "unknown-key",
                format!(
                    "{path}: unknown frontmatter key `{}` is ignored (known keys: {})",
                    entry.key(),
                    KNOWN_KEYS.join(", ")
                ),
            )
        })
        .collect();
    let (anchors, malformed) = anchors(body);
    warnings.extend(malformed.into_iter().map(|heading| {
        KIT.warning(
            "malformed-anchor",
            format!(
                "{path}: heading `{heading}` looks like an anchor and is not one — write it as \
                 `### <ID> — <title>`, with an ID like `TDD-1`"
            ),
        )
    }));
    let mut seen = BTreeSet::new();
    let repeated: BTreeSet<&str> = anchors
        .iter()
        .filter(|anchor| !seen.insert(anchor.id.as_str()))
        .map(|anchor| anchor.id.as_str())
        .collect();
    problems.extend(repeated.into_iter().map(|id| {
        Problem::new(
            path,
            format!("anchor `{id}` is used more than once — a citation must name one rule"),
        )
    }));

    match (title, kind) {
        (Some(title), Some(kind)) if problems.is_empty() => Ok(Parsed {
            document: GuidanceDocument {
                path: path.to_string(),
                title,
                kind,
                trust_model,
                stages,
                scope,
                reviewers: reviewers.unwrap_or_else(|| default_reviewers(kind)),
                anchors,
                body: body.to_string(),
            },
            warnings,
        }),
        _ => Err(problems),
    }
}

/// The anchors two or more of `documents` share: a problem on each document
/// but the first, naming the one that uses the ID already. An ID repeated
/// within one document is [`parse`]'s to report.
#[must_use]
pub fn duplicate_anchors(documents: &[GuidanceDocument]) -> Vec<Problem> {
    let mut first: BTreeMap<&str, &str> = BTreeMap::new();
    let mut problems = Vec::new();
    for document in documents {
        for anchor in &document.anchors {
            let owner = *first.entry(&anchor.id).or_insert(&document.path);
            if owner != document.path {
                problems.push(Problem::new(
                    &document.path,
                    format!(
                        "anchor `{}` is already used in {owner} — a citation must name one rule",
                        anchor.id
                    ),
                ));
            }
        }
    }
    problems
}

/// The file at `path`, whole, as the one guidance document of a repository
/// that has none: a practice for every stage and reviewer, with no scope
/// and no anchors.
#[must_use]
pub fn fallback(path: &str, text: String) -> GuidanceDocument {
    GuidanceDocument {
        path: path.to_string(),
        title: path.to_string(),
        kind: Kind::Practice,
        trust_model: false,
        stages: Stage::ALL.to_vec(),
        scope: None,
        reviewers: Reviewer::ALL.to_vec(),
        anchors: Vec::new(),
        body: text,
    }
}

/// The anchors of `body`, and the text of each heading that reads as an
/// attempt at one.
fn anchors(body: &str) -> (Vec<Anchor>, Vec<String>) {
    let mut anchors = Vec::new();
    let mut malformed = Vec::new();
    let mut heading: Option<String> = None;
    for event in Parser::new_ext(body, crate::markdown_options()) {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = &mut heading {
                    heading.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(heading) = &mut heading {
                    heading.push(' ');
                }
            }
            Event::End(TagEnd::Heading(level)) => {
                let text = heading.take().unwrap_or_default();
                match anchor(&text) {
                    Some(anchor) if level == HeadingLevel::H3 => anchors.push(anchor),
                    None if !is_attempt(&text) => {}
                    Some(_) | None => malformed.push(text.trim().to_string()),
                }
            }
            _ => {}
        }
    }
    (anchors, malformed)
}

/// The anchor a heading's `text` names: `<ID> — <title>`.
fn anchor(text: &str) -> Option<Anchor> {
    let (id, title) = text.split_once('—')?;
    if !id.ends_with(char::is_whitespace) || !title.starts_with(char::is_whitespace) {
        return None;
    }
    let (id, title) = (id.trim(), title.trim());
    (is_id(id) && !title.is_empty()).then(|| Anchor {
        id: id.to_string(),
        title: title.to_string(),
    })
}

/// Whether `id` is an anchor ID:
/// `[A-Z][A-Z0-9]*(-[A-Z0-9]+)*-[1-9][0-9]*`.
fn is_id(id: &str) -> bool {
    let word = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    let Some((name, number)) = id.rsplit_once('-') else {
        return false;
    };
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.split('-').all(word)
        && number.starts_with(|c: char| ('1'..='9').contains(&c))
        && number.chars().all(|c| c.is_ascii_digit())
}

/// Whether a heading's `text`, which is no anchor, reads as an attempt at
/// one: it begins with an ID but for case and leading zeros, and what
/// follows is nothing or a separator (`TDD-1: title`, `tdd-1 - title`).
/// `UTF-8 handling` is prose.
fn is_attempt(text: &str) -> bool {
    let text = text.trim();
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(text.len());
    let word = text[..end].trim_end_matches('-');
    let Some((name, number)) = word.rsplit_once('-') else {
        return false;
    };
    let id = format!(
        "{}-{}",
        name.to_ascii_uppercase(),
        number.trim_start_matches('0')
    );
    let rest = text[word.len()..].trim_start();
    is_id(&id) && (rest.is_empty() || rest.starts_with([':', '-', '–', '—']))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "docs/guidance/a.md";

    /// A document of `extra` frontmatter lines beside a valid title, kind
    /// and stages, with `body`.
    fn text(extra: &str, body: &str) -> String {
        format!("---\ntitle: A\nkind: practice\nstages: [plan]\n{extra}---\n\n{body}")
    }

    fn problems(text: &str) -> Vec<String> {
        parse(PATH, text)
            .unwrap_err()
            .into_iter()
            .map(|problem| {
                assert_eq!(problem.path, PATH);
                problem.message
            })
            .collect()
    }

    /// The one problem of `text`, which must name every one of `needles`.
    fn problem_naming(text: &str, needles: &[&str]) {
        let found = problems(text);
        assert_eq!(found.len(), 1, "{found:?}");
        for needle in needles {
            assert!(found[0].contains(needle), "{needle}: {}", found[0]);
        }
    }

    fn warnings(text: &str) -> Vec<(String, String)> {
        parse(PATH, text)
            .unwrap()
            .warnings
            .into_iter()
            .map(|warning| (warning.code, warning.message))
            .collect()
    }

    #[test]
    fn a_whole_document_reads_in_catalogue_order() {
        let parsed = parse(
            PATH,
            "---\ntitle: ' Testing '\nkind: architecture\nstages: [review, plan, review]\n\
             scope: ['src/**', docs/]\nreviewers: [security, ac, security]\n---\n\nIntro.\n\n\
             ### TDD-1 — Write the test first\n\nBecause.\n\n### API-DOCS-12 — `Errors` listed\n",
        )
        .unwrap();
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let document = parsed.document;
        assert_eq!(document.path, PATH);
        assert_eq!(document.title, "Testing");
        assert_eq!(document.kind, Kind::Architecture);
        assert_eq!(document.stages, [Stage::Plan, Stage::Review]);
        assert_eq!(document.reviewers, [Reviewer::Ac, Reviewer::Security]);
        assert_eq!(document.scope.unwrap().patterns(), ["src/**", "docs/"]);
        assert_eq!(
            document.anchors,
            [
                Anchor {
                    id: "TDD-1".to_string(),
                    title: "Write the test first".to_string()
                },
                Anchor {
                    id: "API-DOCS-12".to_string(),
                    title: "Errors listed".to_string()
                },
            ]
        );
        assert!(document.body.starts_with("Intro.\n"), "{:?}", document.body);
    }

    #[test]
    fn omitted_reviewers_and_scope_take_their_defaults() {
        for (kind, reviewers) in [
            (
                "architecture",
                &[Reviewer::Architecture, Reviewer::ArchitecturalFit][..],
            ),
            (
                "practice",
                &[Reviewer::Architecture, Reviewer::ArchitecturalFit],
            ),
            ("premise", Reviewer::ALL),
        ] {
            let text = format!("---\ntitle: A\nkind: {kind}\nstages: [plan]\n---\nBody.\n");
            let document = parse(PATH, &text).unwrap().document;
            assert_eq!(document.reviewers, reviewers, "{kind}");
            assert!(document.scope.is_none());
        }
    }

    #[test]
    fn a_file_without_readable_frontmatter_is_a_problem() {
        problem_naming("# Just markdown\n", &["no frontmatter", "move the file"]);
        problem_naming("---\ntitle: [\n---\n", &["cannot be read"]);
        problem_naming(
            "---\ntitle: A\nkind: practice\nstages: plan\n---\n",
            &["cannot be read"],
        );
        assert_eq!(
            decode(PATH, vec![0xff, 0xfe]).unwrap_err().path,
            PATH,
            "text that is not UTF-8"
        );
        assert_eq!(decode(PATH, b"ok".to_vec()).unwrap(), "ok");
    }

    #[test]
    fn a_missing_or_blank_required_key_is_a_problem() {
        problem_naming("---\nkind: practice\nstages: [plan]\n---\n", &["`title`"]);
        problem_naming(
            "---\ntitle: ' '\nkind: practice\nstages: [plan]\n---\n",
            &["`title`"],
        );
        problem_naming("---\ntitle: A\nstages: [plan]\n---\n", &["`kind`"]);
        problem_naming("---\ntitle: A\nkind: practice\n---\n", &["`stages`"]);
    }

    #[test]
    fn an_unknown_value_is_a_problem_listing_the_valid_ones() {
        problem_naming(
            "---\ntitle: A\nkind: rule\nstages: [plan]\n---\n",
            &["`kind`", "'rule'", "architecture, practice, premise"],
        );
        problem_naming(
            "---\ntitle: A\nkind: practice\nstages: [plan, ship]\n---\n",
            &["`stages`", "'ship'", "plan, implement, review"],
        );
        problem_naming(
            &text("reviewers: [follow-up]\n", ""),
            &["`reviewers`", "'follow-up'", "architectural-fit"],
        );
    }

    /// A premise of `extra` frontmatter lines, for every stage.
    fn premise(extra: &str) -> String {
        format!("---\ntitle: A\nkind: premise\nstages: [plan, implement, review]\n{extra}---\n")
    }

    #[test]
    fn a_trust_model_is_a_premise_marked_as_one() {
        for (extra, marked) in [
            ("trust_model: true\n", true),
            ("trust_model: false\n", false),
            ("trust_model:\n", false),
            ("", false),
        ] {
            let parsed = parse(PATH, &premise(extra)).unwrap();
            assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
            assert_eq!(parsed.document.trust_model, marked, "{extra:?}");
        }
        let unmarked = text("trust_model: false\nscope: [src/]\n", "");
        assert!(!parse(PATH, &unmarked).unwrap().document.trust_model);
        assert!(!fallback(PATH, String::new()).trust_model);
    }

    #[test]
    fn a_trust_model_that_would_not_reach_every_reviewer_is_a_problem() {
        let marked = |kind: &str, stages: &str| {
            format!("---\ntitle: A\nkind: {kind}\nstages: [{stages}]\ntrust_model: true\n---\n")
        };
        for (text, key) in [
            (marked("practice", "plan, review"), "`kind: premise`"),
            (marked("premise", "implement, review"), "add plan"),
            (marked("premise", "plan"), "add review"),
            (premise("trust_model: true\nscope: [src/]\n"), "`scope`"),
            (
                premise("trust_model: true\nreviewers: [security]\n"),
                "`reviewers`",
            ),
        ] {
            problem_naming(&text, &["`trust_model: true`", key]);
        }
        let found = problems(
            "---\nkind: practice\nstages: [implement]\ntrust_model: true\nscope: [/src]\n\
             reviewers: [ac]\n---\n",
        );
        assert_eq!(
            found.len(),
            7,
            "all of them, title and scope too: {found:?}"
        );
    }

    #[test]
    fn a_trust_model_that_is_no_boolean_hides_no_other_problem() {
        for value in ["'true'", "2", "[true]", "{a: true}"] {
            let extra = format!("trust_model: {value}\n");
            problem_naming(&premise(&extra), &["`trust_model`", "true, false"]);
            let found = problems(&format!("---\nkind: rule\nstages: [ship]\n{extra}---\n"));
            assert_eq!(found.len(), 4, "{value}: {found:?}");
        }
    }

    #[test]
    fn an_empty_list_is_a_problem() {
        problem_naming(
            "---\ntitle: A\nkind: practice\nstages: []\n---\n",
            &["`stages`", "empty list"],
        );
        problem_naming(&text("scope: []\n", ""), &["`scope`", "empty list"]);
        problem_naming(&text("reviewers: []\n", ""), &["`reviewers`", "empty list"]);
    }

    #[test]
    fn every_problem_of_a_document_is_reported_together() {
        let found = problems(
            "---\nkind: rule\nstages: [ship]\nscope: [/src, 'a[']\n---\n\n\
             ### A-1 — One\n\n### A-1 — Two\n",
        );
        assert_eq!(found.len(), 6, "{found:?}");
        assert!(found.iter().any(|m| m.contains("`/src`")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`a[`")), "{found:?}");
        assert!(found.iter().any(|m| m.contains("`A-1`")), "{found:?}");
    }

    #[test]
    fn an_unknown_key_is_a_warning() {
        let found = warnings(&text("owner: me\n", ""));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "guidance.unknown-key");
        assert!(found[0].1.contains(PATH) && found[0].1.contains("`owner`"));
    }

    #[test]
    fn a_heading_in_a_code_block_is_no_anchor() {
        let document = parse(PATH, &text("", "```md\n### TDD-1 — Not here\n```\n"))
            .unwrap()
            .document;
        assert!(document.anchors.is_empty());
    }

    #[test]
    fn a_heading_that_attempts_an_anchor_warns() {
        for heading in [
            "### TDD-1",
            "### TDD-1: Title",
            "### TDD-1 - Title",
            "### TDD-1 -- Title",
            "### TDD-1 – Title",
            "### TDD-1—Title",
            "### TDD-1 —",
            "### tdd-1 — Title",
            "### TDD-01 — Title",
            "## TDD-1 — Title",
            "#### TDD-1 — Title",
        ] {
            let source = text("", &format!("{heading}\n"));
            let found = warnings(&source);
            assert_eq!(found.len(), 1, "{heading}: {found:?}");
            assert_eq!(found[0].0, "guidance.malformed-anchor");
            assert!(
                found[0].1.contains(PATH)
                    && found[0].1.contains(heading.trim_start_matches(['#', ' '])),
                "{heading}: {}",
                found[0].1
            );
            assert!(parse(PATH, &source).unwrap().document.anchors.is_empty());
        }
    }

    #[test]
    fn a_heading_of_prose_neither_warns_nor_anchors() {
        for heading in [
            "### UTF-8 handling",
            "### Testing — why",
            "### SHA-256-bit keys",
            "### Phase 1 — Start",
            "## Overview",
        ] {
            let parsed = parse(PATH, &text("", &format!("{heading}\n"))).unwrap();
            assert!(
                parsed.warnings.is_empty(),
                "{heading}: {:?}",
                parsed.warnings
            );
            assert!(parsed.document.anchors.is_empty(), "{heading}");
        }
    }

    #[test]
    fn a_duplicated_anchor_names_its_files() {
        problem_naming(
            &text("", "### A-1 — One\n\n### A-1 — Two\n\n### A-1 — Three\n"),
            &["`A-1`", "more than once"],
        );
        let document = |path: &str, body: &str| parse(path, &text("", body)).unwrap().document;
        let documents = [
            document("a.md", "### A-1 — One\n\n### B-1 — B\n"),
            document("b.md", "### C-1 — C\n"),
            document("c.md", "### A-1 — Two\n"),
        ];
        let found = duplicate_anchors(&documents);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].path, "c.md");
        assert!(found[0].message.contains("`A-1`") && found[0].message.contains("a.md"));
    }

    #[test]
    fn the_fallback_applies_everywhere_and_keeps_the_whole_file() {
        let document = fallback("CLAUDE.md", "---\nnot: parsed\n---\n### A-1 — x\n".into());
        assert_eq!(document.title, "CLAUDE.md");
        assert_eq!(document.kind, Kind::Practice);
        assert_eq!(document.stages, Stage::ALL);
        assert_eq!(document.reviewers, Reviewer::ALL);
        assert!(document.scope.is_none() && document.anchors.is_empty());
        assert!(document.body.starts_with("---\n"));
    }

    #[test]
    fn every_vocabulary_value_reads_back() {
        for kind in Kind::ALL {
            assert_eq!(kind.to_string().parse::<Kind>().unwrap(), *kind);
        }
        for stage in Stage::ALL {
            assert_eq!(stage.to_string().parse::<Stage>().unwrap(), *stage);
        }
        for reviewer in Reviewer::ALL {
            assert_eq!(reviewer.to_string().parse::<Reviewer>().unwrap(), *reviewer);
        }
        assert_eq!(Reviewer::ALL.len(), 14);
    }
}
