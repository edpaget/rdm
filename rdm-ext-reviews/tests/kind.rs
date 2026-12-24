//! The review kind as the reviews extension declares it: a registry knows
//! it once the extension is on its host, its path and label are the ones
//! the CLI spells, its commit-reference hook finds the commits a review
//! names, and its typed view keeps a review file's text — the canonical
//! layout, every field, the keys rdm does not declare, and tags as the
//! kernel reads and writes them.

use std::collections::{BTreeSet, HashSet};
use std::str::FromStr;
use std::sync::LazyLock;

use rdm_core::document::{DeclaredKeys, Document};
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{AnchorState, ReviewGuidance, ReviewTarget};
use rdm_core::vocabulary::base_registry;
use rdm_core::vocabulary::{ACTIVE, IMPLEMENTS, REVIEW};
use rdm_ext_reviews::ReviewsExtension;
use rdm_ext_reviews::kind::{review_entity, review_path};
use rdm_ext_reviews::model::{
    Anchor, CommentDoc, CommentDocKind, CommitRepo, Review, ReviewComment, ReviewCommentStatus,
    ReviewState, Verdict,
};
use rdm_host::ExtensionHost;
use rdm_kernel::Timestamp;
use rdm_kernel::describe::{EntityInfo, FieldInfo, ValueFlagInfo};
use rdm_kernel::doc::Doc;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::kind::{KindRegistry, Parts};
use rdm_kernel::store::{DirEntryKind, MemoryStore, RelPath, Store};
use rdm_kernel::tags;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A host over the base registry and the reviews extension.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(base_registry())
        .extension(Box::new(ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// The registry of [`host`].
fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| host().into_kinds());
    &KINDS
}

// -- the kind, its path and its label --

#[test]
fn the_review_kind_is_registered_by_its_extension() {
    assert!(base_registry().kind(REVIEW).is_none());

    let kind = kinds().kind(REVIEW).expect("the review kind");
    let layouts: Vec<&str> = kind.layouts().iter().map(|l| l.name).collect();
    assert_eq!(layouts, [ACTIVE]);
    assert!(kind.view_check().is_some());
    assert_eq!(
        kind.parts().copied(),
        Some(Parts {
            field: "comments",
            name: "comment",
            number: "id",
            body: "body",
            fragment: Some("c"),
        })
    );
    let implements = kind.reference(IMPLEMENTS).unwrap();
    assert_eq!(implements.rel, IMPLEMENTS);
    assert_eq!(
        kinds().label_path("projects/p/reviews/2026-07-01-1430-a1b2.md"),
        "review/2026-07-01-1430-a1b2"
    );
}

#[test]
fn the_path_builder_spells_where_a_review_lives() {
    assert_eq!(
        review_path("fbm", "2026-07-01-1430-a1b2").as_str(),
        "projects/fbm/reviews/2026-07-01-1430-a1b2.md"
    );

    // The path the kind builds classifies back to the kind, its layout and
    // its bindings.
    let values = [("project", "p"), ("review", "2026-07-01-1430-a1b2")];
    let path = kinds().path(REVIEW, ACTIVE, &values).unwrap();
    assert_eq!(path, review_path("p", "2026-07-01-1430-a1b2"));
    let at = kinds().classify(path.as_str()).unwrap();
    assert_eq!(at.kind(), REVIEW, "{path}");
    assert_eq!(at.layout(), ACTIVE, "{path}");
    for (var, value) in at.bindings() {
        let expected = values.iter().find(|(k, _)| k == var).map(|(_, v)| *v);
        assert_eq!(Some(value.as_str()), expected, "{path}");
    }
}

#[test]
fn the_review_reference_field_expands_bare_entries() {
    let implements = kinds().kind(REVIEW).unwrap().reference("implements");
    assert_eq!(
        implements.unwrap().relative_ref(&[], "task/fix").as_deref(),
        Some("task/fix")
    );
    assert!(kinds().kind(REVIEW).unwrap().reference("target").is_none());
}

// -- what the kind describes --

/// Asserts that the field names `entity` describes match the keys serde
/// produces when serializing `sample`. Only top-level names are compared:
/// a dotted name (e.g. `comments.status`) documents a nested field, which
/// serde reports under its parent key rather than at the top level.
fn assert_fields_match<T: Serialize>(sample: &T, entity: &EntityInfo) {
    let value = serde_json::to_value(sample).expect("sample should serialize");
    let serde_keys: HashSet<&str> = value
        .as_object()
        .expect("sample should serialize to a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    let describe_keys: HashSet<&str> = entity
        .fields
        .iter()
        .map(|f| f.name)
        .filter(|name| !name.contains('.'))
        .collect();
    assert_eq!(serde_keys, describe_keys, "{}", entity.name);
}

// Not named `drift_review`: in the review domain "drift" means anchor
// drift, and this test checks serde/describe field agreement, not anchors.
#[test]
fn describe_review_fields_match() {
    let sample = Review {
        id: "2026-07-01-1430-a1b2".to_string(),
        author: "ed".to_string(),
        target: ReviewTarget::Item(ItemRef::Task {
            slug: "fix-login".to_string(),
        }),
        state: ReviewState::Submitted,
        verdict: Some(Verdict::RequestChanges),
        created: Timestamp::now(),
        submitted: Some(Timestamp::now()),
        created_commit: Some("abc123".to_string()),
        comments: vec![],
        implements: None,
        change_branch: None,
        // Set so the optional keys are serialized and compared against
        // the described `follows`, `rechecked` and `guidance` fields.
        follows: Some("2026-06-30-0900-c3d4".to_string()),
        rechecked: vec!["rdm:review/2026-06-30-0900-c3d4#c1".to_string()],
        guidance: Some(ReviewGuidance {
            revision: "a".repeat(40),
            documents: vec!["docs/guidance/testing.md".to_string()],
        }),
    };
    assert_fields_match(&sample, &review_entity());
}

fn field(entity: &EntityInfo, name: &str) -> FieldInfo {
    entity
        .fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{} describes {name}", entity.name))
        .clone()
}

#[test]
fn describe_review_comment_status_covers_every_variant() {
    let field = field(&review_entity(), "comments.status");
    let parsed: Vec<ReviewCommentStatus> = field
        .enum_values
        .iter()
        .map(|v| ReviewCommentStatus::from_str(v).expect("value parses"))
        .collect();
    // Exhaustive: adding a variant fails to compile this match until it
    // is added to the list below, and so must be described.
    let variants = |s: ReviewCommentStatus| match s {
        ReviewCommentStatus::Open
        | ReviewCommentStatus::Addressed
        | ReviewCommentStatus::WontFix => {}
    };
    for status in [
        ReviewCommentStatus::Open,
        ReviewCommentStatus::Addressed,
        ReviewCommentStatus::WontFix,
    ] {
        variants(status);
        assert!(parsed.contains(&status), "{status} missing");
    }
    assert_eq!(parsed.len(), 3, "no duplicate or extra values");
}

#[test]
fn review_comment_status_metadata_matches_the_status_type() {
    use ReviewCommentStatus as S;
    let _ = |s: S| match s {
        S::Open | S::Addressed | S::WontFix => {}
    };
    let all = [S::Open, S::Addressed, S::WontFix];
    let f = field(&review_entity(), "comments.status");
    let names: Vec<String> = all.iter().map(ToString::to_string).collect();
    assert_eq!(f.enum_values, names.as_slice());
    let terminal: Vec<String> = all
        .iter()
        .filter(|s| s.is_terminal())
        .map(ToString::to_string)
        .collect();
    assert_eq!(f.terminal_values, terminal);
    let flags: Vec<(String, &str)> = all
        .iter()
        .filter_map(|s| s.note().map(|n| (s.to_string(), n.flag())))
        .collect();
    let got: Vec<(String, &str)> = f
        .value_flags
        .iter()
        .map(|vf| (vf.value.to_string(), vf.flag))
        .collect();
    assert_eq!(got, flags);
    assert_eq!(
        f.value_flags,
        vec![ValueFlagInfo {
            value: "addressed",
            flag: "applied-commit"
        }]
    );
}

// -- a review file is read as rdm wrote it --

#[test]
fn parse_review_document_phase_target_submitted() {
    let content = r###"---
id: 2026-07-01-1430-a1b2
author: ed.paget@gmail.com
target:
  kind: phase
  roadmap: comments-and-llm-edits
  stem: core-review-model
state: submitted
verdict: request-changes
created: 2026-07-01T14:30:00Z
submitted: 2026-07-01T14:55:00Z
created_commit: a1b2c3d
comments:
  - id: 1
    status: open
    anchor:
      anchor_type: text-quote
      quote: "## Acceptance Criteria"
      prefix: "right?\n\n"
      suffix: "\n\n- [ ] Criterion"
    body: |
      This criterion contradicts step 3 — tighten it.
---

Overall review summary markdown goes here.
"###;
    let doc: Document<Review> = Document::parse(content).unwrap();
    let review = &doc.frontmatter;
    assert_eq!(review.id, "2026-07-01-1430-a1b2");
    assert_eq!(review.author, "ed.paget@gmail.com");
    assert_eq!(
        review.target,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "comments-and-llm-edits".to_string(),
            stem: "core-review-model".to_string(),
        })
    );
    assert_eq!(review.state, ReviewState::Submitted);
    assert_eq!(review.verdict, Some(Verdict::RequestChanges));
    assert_eq!(review.created, "2026-07-01T14:30:00Z".parse().unwrap());
    assert_eq!(
        review.submitted,
        Some("2026-07-01T14:55:00Z".parse().unwrap())
    );
    assert_eq!(review.created_commit.as_deref(), Some("a1b2c3d"));
    assert_eq!(review.comments.len(), 1);
    let comment = &review.comments[0];
    assert_eq!(comment.id, 1);
    assert_eq!(comment.doc, None);
    assert_eq!(comment.status, ReviewCommentStatus::Open);
    assert_eq!(comment.applied_commit, None);
    assert_eq!(
        comment.anchor,
        Some(Anchor::TextQuote {
            quote: "## Acceptance Criteria".to_string(),
            prefix: "right?\n\n".to_string(),
            suffix: "\n\n- [ ] Criterion".to_string(),
        })
    );
    // Note: the block scalar's trailing newline is clipped because the
    // frontmatter splitter cuts the YAML at the closing `---` delimiter.
    assert_eq!(
        comment.body,
        "This criterion contradicts step 3 — tighten it."
    );
    assert_eq!(comment.reply, None);
    assert_eq!(doc.body, "Overall review summary markdown goes here.\n");
}

#[test]
fn parse_review_document_draft_omits_verdict_and_submitted() {
    let content = r#"---
id: 2026-07-01-0900-c3d4
author: reviewer-agent
target:
  kind: task
  slug: fix-login
state: draft
created: 2026-07-01T09:00:00Z
comments: []
---

Draft in progress.
"#;
    let doc: Document<Review> = Document::parse(content).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Draft);
    assert_eq!(doc.frontmatter.verdict, None);
    assert_eq!(doc.frontmatter.submitted, None);
    assert_eq!(doc.frontmatter.created_commit, None);
    assert!(doc.frontmatter.comments.is_empty());
}

#[test]
fn parse_review_document_roadmap_target_with_doc_scoped_comment() {
    let content = r#"---
id: 2026-07-01-1000-e5f6
author: ed
target:
  kind: roadmap
  roadmap: comments-and-llm-edits
state: submitted
verdict: comment
created: 2026-07-01T10:00:00Z
submitted: 2026-07-01T10:05:00Z
comments:
  - id: 1
    doc:
      kind: phase
      stem: phase-2-ops
    status: addressed
    applied_commit: f00dfeed
    body: Scoped to a phase of the roadmap.
    reply: Done in f00dfeed.
  - id: 2
    status: wont-fix
    body: Whole-roadmap comment without doc or anchor.
---

Roadmap-level review.
"#;
    let doc: Document<Review> = Document::parse(content).unwrap();
    assert_eq!(
        doc.frontmatter.target,
        ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "comments-and-llm-edits".to_string()
        })
    );
    let first = &doc.frontmatter.comments[0];
    assert_eq!(
        first.doc,
        Some(CommentDoc {
            kind: CommentDocKind::Phase,
            stem: "phase-2-ops".to_string(),
        })
    );
    assert_eq!(first.status, ReviewCommentStatus::Addressed);
    assert_eq!(first.applied_commit.as_deref(), Some("f00dfeed"));
    // A file with no `applied_commit_repo` key loads as "not recorded",
    // and that absence is not written back.
    assert_eq!(first.applied_commit_repo, None);
    assert!(!doc.render().unwrap().contains("applied_commit_repo"));
    assert_eq!(first.reply.as_deref(), Some("Done in f00dfeed."));
    let second = &doc.frontmatter.comments[1];
    assert_eq!(second.doc, None);
    assert_eq!(second.anchor, None);
    assert_eq!(second.status, ReviewCommentStatus::WontFix);
}

#[test]
fn parse_review_document_unknown_anchor_round_trips_losslessly() {
    let content = r#"---
id: 2026-07-01-1100-abcd
author: future-rdm
target:
  kind: task
  slug: fix-login
state: submitted
verdict: approve
created: 2026-07-01T11:00:00Z
submitted: 2026-07-01T11:01:00Z
comments:
  - id: 1
    status: open
    anchor:
      anchor_type: heading-path
      start: 3
      end: 7
    body: Anchored by a future anchor type.
---

Summary.
"#;
    let doc: Document<Review> = Document::parse(content).unwrap();
    let anchor = doc.frontmatter.comments[0].anchor.as_ref().unwrap();
    match anchor {
        Anchor::Unknown { anchor_type, raw } => {
            assert_eq!(anchor_type, "heading-path");
            assert_eq!(
                raw.get("start").and_then(serde_json::Value::as_i64),
                Some(3)
            );
            assert_eq!(raw.get("end").and_then(serde_json::Value::as_i64), Some(7));
        }
        other => panic!("expected Anchor::Unknown, got {other:?}"),
    }
    // Render and re-parse: the unknown anchor survives verbatim.
    let rendered = doc.render().unwrap();
    let reparsed: Document<Review> = Document::parse(&rendered).unwrap();
    assert_eq!(reparsed.frontmatter, doc.frontmatter);
    assert_eq!(reparsed.body, doc.body);
}

/// A submitted review whose only comment carries `anchor`, a block of
/// YAML indented four spaces.
fn review_with_anchor(anchor: &str) -> String {
    format!(
        r#"---
id: 2026-07-01-1100-abcd
author: future-rdm
target:
  kind: task
  slug: fix-login
state: submitted
verdict: approve
created: 2026-07-01T11:00:00Z
submitted: 2026-07-01T11:01:00Z
comments:
  - id: 1
    status: open
    anchor:
{anchor}    body: Anchored by a shape this build does not know.
---

Summary.
"#
    )
}

/// Reads a review, writes it back and reads the result: the anchor of
/// its first comment as it stands after a read followed by a write.
fn anchor_after_read_then_write(content: &str) -> (String, serde_json::Value) {
    let doc: Document<Review> = Document::parse(content).unwrap();
    let rendered = doc.render().unwrap();
    let reread: Document<Review> = Document::parse(&rendered).unwrap();
    assert_eq!(reread.frontmatter, doc.frontmatter);
    assert_eq!(reread.body, doc.body);
    match reread.frontmatter.comments[0].anchor.clone() {
        Some(Anchor::Unknown { anchor_type, raw }) => (anchor_type, raw),
        other => panic!("expected Anchor::Unknown, got {other:?}"),
    }
}

#[test]
fn an_unrecognised_anchor_keeps_every_field_and_value_through_read_then_write() {
    use serde_json::json;

    let content = review_with_anchor(
        r#"      anchor_type: heading-path
      label: 'true'
      pinned: true
      stale: false
      depth: 3
      weight: 0.5
      parent: null
      path:
        - Intro
        - '12'
      span:
        from: 2
        to: 9
        note: kept
"#,
    );
    let (anchor_type, raw) = anchor_after_read_then_write(&content);

    assert_eq!(anchor_type, "heading-path");
    let fields = raw.as_object().expect("the anchor is a mapping");
    assert_eq!(fields.len(), 9, "{raw}");
    assert_eq!(fields.get("anchor_type"), Some(&json!("heading-path")));
    // A string that spells a boolean stays a string.
    assert_eq!(fields.get("label"), Some(&json!("true")));
    // A boolean stays a boolean.
    assert_eq!(fields.get("pinned"), Some(&json!(true)));
    assert_eq!(fields.get("stale"), Some(&json!(false)));
    assert_eq!(fields.get("depth"), Some(&json!(3)));
    assert_eq!(fields.get("weight"), Some(&json!(0.5)));
    // A null value keeps its key.
    assert_eq!(fields.get("parent"), Some(&serde_json::Value::Null));
    // A string that spells a number stays a string, inside a list too.
    assert_eq!(fields.get("path"), Some(&json!(["Intro", "12"])));
    assert_eq!(
        fields.get("span"),
        Some(&json!({"from": 2, "to": 9, "note": "kept"}))
    );
}

#[test]
fn a_malformed_line_range_anchor_keeps_every_field_and_value_through_read_then_write() {
    use serde_json::json;

    let content = review_with_anchor(
        r#"      anchor_type: line-range
      start_line: 0
      end_line: 4
      snippet: 'no'
      context:
        - before
        - after
"#,
    );
    let (anchor_type, raw) = anchor_after_read_then_write(&content);

    assert_eq!(anchor_type, "line-range");
    let fields = raw.as_object().expect("the anchor is a mapping");
    assert_eq!(fields.len(), 5, "{raw}");
    assert_eq!(fields.get("anchor_type"), Some(&json!("line-range")));
    assert_eq!(fields.get("start_line"), Some(&json!(0)));
    assert_eq!(fields.get("end_line"), Some(&json!(4)));
    assert_eq!(fields.get("snippet"), Some(&json!("no")));
    assert_eq!(fields.get("context"), Some(&json!(["before", "after"])));
}

#[test]
fn parse_review_document_dangling_target_parses_without_error() {
    // The target roadmap/stem need not exist anywhere — parsing never
    // consults the store, so renames/deletions cannot corrupt reviews.
    let content = r#"---
id: 2026-07-01-1200-dead
author: ed
target:
  kind: phase
  roadmap: renamed-away
  stem: phase-9-gone
state: submitted
verdict: request-changes
created: 2026-07-01T12:00:00Z
submitted: 2026-07-01T12:10:00Z
comments: []
---

Still loads.
"#;
    let doc: Document<Review> = Document::parse(content).unwrap();
    assert_eq!(
        doc.frontmatter.target,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "renamed-away".to_string(),
            stem: "phase-9-gone".to_string(),
        })
    );
}

#[test]
fn render_review_document_round_trip() {
    let original = Document {
        frontmatter: Review {
            id: "2026-07-01-1430-a1b2".to_string(),
            author: "ed.paget@gmail.com".to_string(),
            target: ReviewTarget::Item(ItemRef::Phase {
                roadmap: "comments-and-llm-edits".to_string(),
                stem: "core-review-model".to_string(),
            }),
            state: ReviewState::Submitted,
            verdict: Some(Verdict::RequestChanges),
            created: "2026-07-01T14:30:00Z".parse().unwrap(),
            submitted: Some("2026-07-01T14:55:00Z".parse().unwrap()),
            created_commit: Some("a1b2c3d".to_string()),
            comments: vec![
                ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    gating: false,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::TextQuote {
                        quote: "## Acceptance Criteria".to_string(),
                        prefix: "right?\n\n".to_string(),
                        suffix: "\n\n- [ ] Criterion".to_string(),
                    }),
                    body: "Multi-line comment body.\n\nSecond paragraph.\n".to_string(),
                    reply: None,
                },
                ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: Some(ItemRef::Plan {
                        slug: "review-model-plan".to_string(),
                    }),
                    gating: false,
                    id: 2,
                    doc: Some(CommentDoc {
                        kind: CommentDocKind::Phase,
                        stem: "phase-2-ops".to_string(),
                    }),
                    status: ReviewCommentStatus::Addressed,
                    applied_commit: Some("beefcafe".to_string()),
                    applied_commit_repo: Some(CommitRepo::Source),
                    anchor: None,
                    body: "Whole-document comment.".to_string(),
                    reply: Some("Addressed.".to_string()),
                },
            ],
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
        },
        body: "Overall summary.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let rendered = original.render().unwrap();
    assert!(
        rendered.contains("applied_commit_repo: source"),
        "{rendered}"
    );
    // A comment's document is written as an `rdm:` reference, and only
    // on the comment that has one.
    assert_eq!(
        rendered
            .matches("document: rdm:plan/review-model-plan")
            .count(),
        1,
        "{rendered}"
    );
    assert_eq!(rendered.matches("document:").count(), 1, "{rendered}");
    let parsed: Document<Review> = Document::parse(&rendered).unwrap();
    assert_eq!(parsed.frontmatter, original.frontmatter);
    assert_eq!(parsed.body, original.body);
}

/// A submitted review file with the two times given.
fn timed_review(created: &str, submitted: &str) -> String {
    format!(
        "---\nid: 2026-07-01-1430-a1b2\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: submitted\nverdict: approve\ncreated: {created}\nsubmitted: {submitted}\ncomments: []\n---\n\nSummary.\n"
    )
}

/// A time is written with 0, 3, 6 or 9 fractional digits, whichever is the
/// fewest that loses nothing, trailing zeros included.
#[test]
fn a_reviews_times_are_written_back_with_every_digit_they_had() {
    let times = [
        "2026-07-01T14:30:05.120Z",
        "2026-07-01T14:30:05.123400Z",
        "2026-07-01T14:30:05.123456700Z",
        "2026-07-01T14:30:05Z",
    ];
    for created in times {
        for submitted in times {
            let text = timed_review(created, submitted);
            let doc: Document<Review> = Document::parse(&text).unwrap();
            assert_eq!(doc.render().unwrap(), text);
        }
    }
}

#[test]
fn hand_written_review_times_are_rewritten_in_rdms_form() {
    let text = timed_review("2026-7-1 4:3:5.12 UTC", "2026-07-01T14:30:05.1234+0200");
    let doc: Document<Review> = Document::parse(&text).unwrap();
    assert_eq!(
        doc.render().unwrap(),
        timed_review("2026-07-01T04:03:05.120Z", "2026-07-01T12:30:05.123400Z")
    );
}

#[test]
fn render_review_document_omits_absent_optionals() {
    let doc = Document {
        frontmatter: Review {
            id: "2026-07-01-0900-c3d4".to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            state: ReviewState::Draft,
            verdict: None,
            created: "2026-07-01T09:00:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            comments: vec![],
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
        },
        body: String::new(),
        unknown: UnknownKeys::default(),
    };
    let rendered = doc.render().unwrap();
    assert!(!rendered.contains("verdict"));
    assert!(!rendered.contains("submitted"));
    assert!(!rendered.contains("created_commit"));
}

// -- what the writer emits, the reader gives back --

// -- what today's writer emits, the reader gives back --

/// Strings a YAML reader could take for something else: other types,
/// syntax, indentation, line breaks. In the three tests of this section
/// none is the last value of its document; the next section puts them
/// there too.
fn awkward_strings() -> Vec<String> {
    let mut strings: Vec<String> = [
        "",
        " ",
        "plain",
        // Other types' spellings.
        "yes",
        "No",
        "on",
        "OFF",
        "y",
        "n",
        "true",
        "False",
        "null",
        "~",
        "0",
        "-1",
        "123",
        "007",
        "0755",
        "0o17",
        "0x1F",
        "1_000",
        "1.0",
        ".5",
        "1e3",
        "1e999",
        "12345e6789012345678901234567890123456789",
        ".inf",
        "-.inf",
        ".nan",
        "12:30:45",
        "2026-03-13",
        "2026-03-13T10:00:00Z",
        "18446744073709551616",
        // Syntax.
        "- foo",
        "-",
        "---",
        "...",
        "a: b",
        "x:",
        "key: value # comment",
        "#hash",
        "@at",
        "`tick`",
        "!bang",
        "!!str x",
        "*star",
        "&amp",
        "%pct",
        "'single",
        "it's",
        "\"double",
        "a \"q\" b",
        "\\back",
        "?",
        "|",
        "> x",
        "[a]",
        "{a}",
        "a, b",
        "<<",
        // Whitespace and line breaks.
        " leading",
        "trailing ",
        "\ttab",
        "a\tb",
        "multi\nline",
        "multi\n\nline\n",
        "\nlead-nl",
        "trail-nl\n",
        "trail-nls\n\n",
        "  indented first\nsecond",
        "a\n  b\n c",
        "trailing space \nnext",
        "crlf\r\nline",
        "nel\u{85}x",
        "nul\u{0}x",
        // Text.
        "héllo",
        "日本語",
        "emoji 🎉",
        "naïve—dash",
        "## Acceptance Criteria",
        "```rust\nfn x() {}\n```",
        "rdm:phase/auth/phase-1-design",
        "http://x.y/z?a=b#c",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    strings.push("word ".repeat(60));
    strings.push(format!("{}\n{}", "long ".repeat(40), "second ".repeat(40)));
    strings
}

/// Asserts that `doc`, written and read back, is the document written.
fn assert_written_then_read<T>(doc: &Document<T>, what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
{
    let rendered = doc.render().unwrap();
    let read =
        Document::<T>::parse(&rendered).unwrap_or_else(|err| panic!("{what}: {err}\n{rendered}"));
    // An anchor of a type this build does not know keeps its text too.
    assert_eq!(read.frontmatter, doc.frontmatter, "{what}\n{rendered}");
    assert_eq!(read.body, doc.body, "{what}\n{rendered}");
}

#[test]
fn a_review_with_awkward_strings_reads_back_as_written() {
    let comment =
        |id: u32, anchor: Option<Anchor>, body: &str, reply: Option<&str>| ReviewComment {
            anchor_state: None,
            intended_path: None,
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor,
            document: None,
            gating: false,
            body: body.to_string(),
            reply: reply.map(str::to_string),
        };
    for s in awkward_strings() {
        let unknown = Anchor::Unknown {
            anchor_type: "heading-path".to_string(),
            raw: serde_json::json!({
                "anchor_type": "heading-path",
                "label": s,
                "path": [s, "z"],
                "depth": 3,
                "nested": {"values": [1, 2.5, null, true, s]},
            }),
        };
        let anchors = [
            Anchor::TextQuote {
                quote: s.clone(),
                prefix: s.clone(),
                suffix: s.clone(),
            },
            Anchor::LineRange {
                start_line: 3,
                end_line: 4,
                snippet: s.clone(),
            },
            Anchor::FileQuote {
                path: s.clone(),
                quote: s.clone(),
                occurrence: 1,
                start_line: 1,
                end_line: 2,
            },
            unknown,
        ];
        let mut comments: Vec<ReviewComment> = anchors
            .into_iter()
            .zip(1..)
            .map(|(anchor, id)| comment(id, Some(anchor), &s, Some(&s)))
            .collect();
        comments.push(comment(5, None, "The last comment.", Some("Its reply.")));
        let doc = Document {
            frontmatter: Review {
                id: "2026-07-01-1430-a1b2".to_string(),
                author: s.clone(),
                target: ReviewTarget::Change {
                    head: s.clone(),
                    base: Some(s.clone()),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: "2026-07-01T14:30:00Z".parse().unwrap(),
                submitted: Some("2026-07-01T14:55:00Z".parse().unwrap()),
                created_commit: Some(s.clone()),
                comments,
                implements: None,
                change_branch: Some(s.clone()),
                follows: Some(s.clone()),
                rechecked: Vec::new(),
                guidance: Some(ReviewGuidance {
                    revision: s.clone(),
                    documents: vec![s.clone(), s.clone()],
                }),
            },
            body: "Summary.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        assert_written_then_read(&doc, &format!("review strings {s:?}"));
    }
}

// -- a review is read back whole, and written the same a second time --

// -- a document is read back whole, and written the same a second time --
//
// Each string goes in every string position of each kind of document,
// the last one included: a string that ends its frontmatter is the one
// whose final line break the reader could take for the text's own.

/// [`awkward_strings`], and the strings that decide how a value is laid
/// out or what happens to it at the end of the frontmatter.
fn strings_for_every_position() -> Vec<String> {
    let mut strings = awkward_strings();
    strings.extend(
        [
            // One line break at the end, two, and nothing but line breaks.
            "a\n",
            "a\nb\n",
            "a\nb\n\n",
            "\n",
            "\n\n",
            // Lines that end in spaces and tabs.
            "a \nb",
            "a\nb ",
            "a\nb \n",
            "a\t\nb",
            "a\nb\t",
            "trail\t",
            // A multi-line string that starts with a space, a tab and a
            // line break.
            " a\nb",
            "\ta\nb",
            "\n\na",
            "a\r\nb\r\n",
            // Characters a block scalar cannot carry.
            "a\u{85}b",
            "a\nb\u{85}",
            "a\u{2028}b",
            "a\nb\u{2028}",
            "a\u{2028}\n",
            "a\u{2029}b",
            "\u{2029}",
            "\u{feff}a",
            "a\nb\u{feff}",
            // Quotes and backslashes.
            "'",
            "''",
            "\"",
            "\"a\"",
            "a'b\"c",
            "\\",
            "a\\nb",
            "C:\\x",
        ]
        .map(String::from),
    );
    strings.push("x".repeat(250));
    strings.push(format!("{}  {}", "a".repeat(120), "b".repeat(120)));
    strings
}

/// Asserts that `frontmatter`, written as a document, reads back as
/// exactly what was written, and that what was read is written to the
/// same bytes.
fn assert_stable<T>(frontmatter: T, body: &str, what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
{
    let doc = Document {
        frontmatter,
        body: body.to_string(),
        unknown: UnknownKeys::default(),
    };
    let first = doc.render().unwrap();
    let read = Document::<T>::parse(&first).unwrap_or_else(|err| panic!("{what}: {err}\n{first}"));
    // An anchor of a type this build does not know keeps its text too.
    assert_eq!(read.frontmatter, doc.frontmatter, "{what}\n{first}");
    assert_eq!(read.body, doc.body, "{what}\n{first}");
    let second = read.render().unwrap();
    assert_eq!(second, first, "{what}: written a second time");
}

#[test]
fn a_review_is_read_back_whole_and_written_the_same_twice() {
    for s in strings_for_every_position() {
        let anchors = [
            Anchor::TextQuote {
                quote: s.clone(),
                prefix: s.clone(),
                suffix: s.clone(),
            },
            Anchor::LineRange {
                start_line: 3,
                end_line: 4,
                snippet: s.clone(),
            },
            Anchor::FileQuote {
                path: s.clone(),
                quote: s.clone(),
                occurrence: 2,
                start_line: 1,
                end_line: 2,
            },
            Anchor::Unknown {
                anchor_type: "heading-path".to_string(),
                raw: serde_json::json!({
                    "anchor_type": "heading-path",
                    "label": s,
                    "path": [s, 5, 1.5, true, null, {"deep": s}],
                    "none": [],
                    "nothing": {},
                }),
            },
        ];
        // The last comment has no reply, so its body is the last value.
        let comments = anchors
            .into_iter()
            .zip(1..)
            .map(|(anchor, id)| ReviewComment {
                id,
                doc: Some(CommentDoc {
                    kind: CommentDocKind::Phase,
                    stem: s.clone(),
                }),
                status: ReviewCommentStatus::Addressed,
                applied_commit: Some(s.clone()),
                applied_commit_repo: Some(CommitRepo::Plan),
                anchor: Some(anchor),
                anchor_state: Some(AnchorState::Unknown(s.clone())),
                intended_path: Some(s.clone()),
                document: Some(ItemRef::Phase {
                    roadmap: "r".to_string(),
                    stem: "phase-1-a".to_string(),
                }),
                gating: id == 1,
                body: s.clone(),
                reply: (id < 4).then(|| s.clone()),
            })
            .collect();
        let review = Review {
            id: "2026-07-01-1430-a1b2".to_string(),
            author: s.clone(),
            target: ReviewTarget::Change {
                head: s.clone(),
                base: Some(s.clone()),
            },
            state: ReviewState::Submitted,
            verdict: Some(Verdict::RequestChanges),
            created: "2026-07-01T14:30:00Z".parse().unwrap(),
            submitted: Some("2026-07-01T14:55:00Z".parse().unwrap()),
            created_commit: Some(s.clone()),
            implements: Some(ItemRef::Plan {
                slug: "impl".to_string(),
            }),
            change_branch: Some(s.clone()),
            follows: Some(s.clone()),
            rechecked: vec![s.clone()],
            guidance: None,
            comments,
        };
        assert_stable(review, "Summary.\n", &format!("review {s:?}"));
    }
}

// -- the typed view keeps a file's text --

/// The canonical review file: what rdm itself writes.
const CANONICAL: &str = "---\nid: 2026-07-01-1430-a1b2\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: submitted\nverdict: comment\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:55:00Z\ncomments:\n- id: 1\n  status: open\n  body: |\n    Line one.\n    Line two.\n\n---\n\nSummary.\n";

/// Top-level keys no frontmatter type declares, as another tool might
/// write them.
const BLOCK: &str = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

/// Every value of a block another tool might have written, one top-level
/// key each: numbers and words a YAML reader would retype, quoting, a flow
/// list and a block mapping with a block scalar ending the frontmatter.
const UNKNOWN_BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\n\
    when: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
    meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

/// `content`, a document rdm wrote, with `block` added at the end of its
/// frontmatter.
fn with_block(content: &str, block: &str) -> String {
    let close = content[3..].find("\n---\n").unwrap() + 4;
    format!("{}{block}{}", &content[..close], &content[close..])
}

/// `content`, a canonical document, with [`BLOCK`] after its keys, as rdm
/// writes it: a block scalar that ended the frontmatter no longer does, so
/// the empty line after it goes.
fn with_unknown_keys_as_written(content: &str) -> String {
    let close = content[3..].find("\n---\n").unwrap() + 4;
    let head = &content[..close];
    let head = head
        .strip_suffix('\n')
        .filter(|head| head.ends_with('\n'))
        .unwrap_or(head);
    format!("{head}{BLOCK}{}", &content[close..])
}

/// `content` read as a review and written back.
fn rewritten(content: &str) -> String {
    Document::<Review>::parse(content)
        .unwrap_or_else(|err| panic!("{err}\n{content}"))
        .render()
        .unwrap()
}

/// `content` read as a review from a [`Doc`] writes the same document, and
/// reading it that way gives what [`Document::parse`] gives.
fn assert_viewed_through_a_doc(content: &str, what: &str) {
    let read = Doc::parse(content).unwrap_or_else(|err| panic!("{what}: {err}"));
    let viewed =
        Document::<Review>::from_doc(read.clone()).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(
        viewed,
        Document::<Review>::parse(content).unwrap(),
        "{what}: parse is from_doc of Doc::parse"
    );
    let written = viewed.to_doc().unwrap();
    assert_eq!(written.render().unwrap(), content, "{what}");
    for key in ["other_tool", "meta"] {
        if read.entry(key).is_some() {
            assert_eq!(written.entry(key), read.entry(key), "{what}: {key}");
        }
    }
}

/// `content` read into a [`Doc`] and rendered back.
fn doc_round_trip(content: &str) -> String {
    Doc::parse(content)
        .unwrap_or_else(|err| panic!("{err}\n{content}"))
        .render()
        .unwrap_or_else(|err| panic!("{err}\n{content}"))
}

/// A review holding every mapping a review declares, as rdm writes it.
const CANONICAL_NESTED: &str = "---\nid: 2026-07-01-1430-a1b2\nauthor: ed\ntarget:\n  kind: phase\n  roadmap: r\n  stem: one\nstate: draft\ncreated: 2026-07-01T14:30:00Z\nguidance:\n  revision: abc\n  documents:\n  - docs/a.md\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: one\n  status: open\n  anchor:\n    anchor_type: text-quote\n    quote: q\n    prefix: p\n    suffix: s\n  body: b\n- id: 2\n  status: open\n  anchor:\n    anchor_type: line-range\n    start_line: 1\n    end_line: 2\n    snippet: |-\n      a\n      b\n  body: |\n    c\n\n---\n";

#[test]
fn a_canonical_review_holding_every_nested_mapping_is_written_back_byte_for_byte() {
    let content = CANONICAL_NESTED;
    let read = Document::<Review>::parse(content).unwrap();
    assert!(read.unknown.is_empty());
    assert_eq!(read.render().unwrap(), content);
    assert_viewed_through_a_doc(content, "review");
}

#[test]
fn a_key_nested_in_any_of_a_review_s_values_is_written_back_as_spelled() {
    let mut content = CANONICAL_NESTED.to_string();
    // After the last key of each mapping.
    for (after, column) in [
        ("  stem: one\n", 2),
        ("  - docs/a.md\n", 2),
        ("    stem: one\n", 4),
        ("    suffix: s\n", 4),
        ("  body: b\n", 2),
        ("      b\n", 4),
        ("  body: |\n    c\n", 2),
    ] {
        let at = content.find(after).unwrap() + after.len();
        let pad = " ".repeat(column);
        content.insert_str(at, &format!("{pad}x: 1.10\n{pad}y:\n{pad}- 0123\n"));
    }
    // The body no longer ends the frontmatter.
    let content = content.replace("0123\n\n---", "0123\n---");
    assert_eq!(rewritten(&content), content);
    assert_viewed_through_a_doc(&content, "review");
}

#[test]
fn an_anchor_of_an_unknown_type_keeps_its_values_as_spelled() {
    let content = CANONICAL_NESTED.replace(
        "    anchor_type: text-quote\n    quote: q\n    prefix: p\n    suffix: s\n",
        "    a: 1.10\n    anchor_type: new\n    quote: 'q'\n    z: {k: 0123}\n",
    );
    assert_eq!(rewritten(&content), content);
}

#[test]
fn a_canonical_review_is_read_and_written_back_byte_for_byte() {
    assert_eq!(rewritten(CANONICAL), CANONICAL);
    assert_eq!(doc_round_trip(CANONICAL), CANONICAL, "through a Doc");
    assert_viewed_through_a_doc(CANONICAL, "review");

    let with_keys = with_unknown_keys_as_written(CANONICAL);
    let read = Doc::parse(&with_keys).unwrap();
    assert!(read.entry("other_tool").is_some());
    assert!(read.entry("meta").is_some());
    assert_viewed_through_a_doc(&with_keys, "review with unknown keys");
    let with_keys = with_block(CANONICAL, BLOCK);
    assert_eq!(
        doc_round_trip(&with_keys),
        with_keys,
        "with unknown keys through a Doc"
    );
}

#[test]
fn a_review_without_unknown_keys_is_written_as_before() {
    // Keys out of order, single-quoted strings, flow lists, explicit
    // nulls, and a block scalar ending the frontmatter.
    let content = "---\nauthor: 'ed'\nid: 2026-07-01-1430-a1b2\ntarget: {kind: task, slug: fix-login}\nstate: draft\ncreated: 2026-07-01T14:30:00Z\nverdict: ~\ncomments:\n  - id: 1\n    status: open\n    body: |\n      Line one.\n---\n\nSummary.\n";
    let expected = "---\nid: 2026-07-01-1430-a1b2\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: draft\ncreated: 2026-07-01T14:30:00Z\ncomments:\n- id: 1\n  status: open\n  body: Line one.\n---\n\nSummary.\n";
    assert_eq!(rewritten(content), expected);
}

/// A review with every field set.
fn full_review() -> Review {
    let at = "2026-07-01T14:30:00Z".parse().unwrap();
    let s = || "s".to_string();
    Review {
        id: "2026-07-01-1430-a1b2".to_string(),
        author: s(),
        target: ReviewTarget::Change {
            head: s(),
            base: Some(s()),
        },
        state: ReviewState::Submitted,
        verdict: Some(Verdict::RequestChanges),
        created: at,
        submitted: Some(at),
        created_commit: Some(s()),
        comments: vec![ReviewComment {
            id: 1,
            doc: Some(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: s(),
            }),
            status: ReviewCommentStatus::Open,
            applied_commit: Some(s()),
            applied_commit_repo: Some(CommitRepo::Source),
            anchor: Some(Anchor::TextQuote {
                quote: s(),
                prefix: s(),
                suffix: s(),
            }),
            anchor_state: Some(AnchorState::Unknown(s())),
            intended_path: Some(s()),
            document: Some(ItemRef::Task { slug: s() }),
            gating: false,
            body: s(),
            reply: Some(s()),
        }],
        implements: Some(ItemRef::Plan { slug: s() }),
        change_branch: Some(s()),
        follows: Some(s()),
        rechecked: Vec::new(),
        guidance: Some(ReviewGuidance {
            revision: s(),
            documents: vec![s(), s()],
        }),
    }
}

/// Writes `full` with a block of unknown keys added, reads it, changes a
/// declared field with `mutate` and writes it again: the declared keys are
/// written as rdm writes them, and the block follows them unchanged.
fn assert_unknown_kept_through_a_rewrite<T>(full: T, mutate: impl FnOnce(&mut T), what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone + PartialEq + std::fmt::Debug,
{
    let block = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1, 0123]\n";
    let declared = Document {
        frontmatter: full,
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let content = with_block(&declared.render().unwrap(), block);
    let mut doc = Document::<T>::parse(&content).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(doc.frontmatter, declared.frontmatter, "{what}");

    mutate(&mut doc.frontmatter);
    assert_ne!(doc.frontmatter, declared.frontmatter, "{what}");
    let rendered = doc.render().unwrap();
    let mutated = Document {
        frontmatter: doc.frontmatter.clone(),
        body: doc.body.clone(),
        unknown: UnknownKeys::default(),
    };
    assert_eq!(
        rendered,
        with_block(&mutated.render().unwrap(), block),
        "{what}"
    );
    let reread = Document::<T>::parse(&rendered).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(reread.frontmatter, doc.frontmatter, "{what}");
    assert_eq!(reread.render().unwrap(), rendered, "{what}");
}

/// `full`, with [`UNKNOWN_BLOCK`] in its unknown keys, converts to a
/// [`Doc`] and back with nothing lost.
fn assert_converts_without_loss<T>(full: T, what: &str)
where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone + PartialEq + std::fmt::Debug,
{
    let plain = Document {
        frontmatter: full,
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let doc = Document::<T>::parse(&with_block(&plain.render().unwrap(), UNKNOWN_BLOCK))
        .unwrap_or_else(|err| panic!("{what}: {err}"));
    assert!(!doc.unknown.is_empty(), "{what}");
    let back = Document::<T>::from_doc(doc.to_doc().unwrap())
        .unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_eq!(back, doc, "{what}");
}

#[test]
fn a_rewrite_keeps_every_field_and_the_keys_rdm_does_not_declare() {
    assert_unknown_kept_through_a_rewrite(
        full_review(),
        |r| r.state = ReviewState::Addressed,
        "review",
    );
    assert_converts_without_loss(full_review(), "review");
}

/// `full` with the body `Body.\n`, written; when `block` is not empty,
/// that text read back with `block` added at the end of its frontmatter
/// and written again.
fn written_with_block<T>(full: &T, block: &str) -> String
where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone,
{
    let plain = Document {
        frontmatter: full.clone(),
        body: "Body.\n".to_string(),
        unknown: UnknownKeys::default(),
    }
    .render()
    .unwrap();
    if block.is_empty() {
        return plain;
    }
    Document::<T>::parse(&with_block(&plain, block))
        .unwrap()
        .render()
        .unwrap()
}

/// The cases of one kind: written as it is, with [`UNKNOWN_BLOCK`], with
/// an unknown `|` and `|-` block scalar last, and with a declared `|`,
/// `|-` and `|+` block scalar, which `set_last` makes.
fn rendering_cases_of<T>(
    cases: &mut Vec<(String, String)>,
    kind: &str,
    full: &T,
    set_last: fn(&mut T, String),
) where
    T: Serialize + DeserializeOwned + DeclaredKeys + Clone,
{
    for (case, block) in [
        ("as it is", ""),
        ("with the unknown block", UNKNOWN_BLOCK),
        ("with an unknown | last", "note: |\n  two\n  lines\n"),
        ("with an unknown |- last", "note: |-\n  two\n  lines\n"),
    ] {
        cases.push((format!("{kind} {case}"), written_with_block(full, block)));
    }
    for (header, value) in [("|", "a\nb\n"), ("|-", "a\nb"), ("|+", "a\nb\n\n")] {
        let mut full = full.clone();
        set_last(&mut full, value.to_string());
        cases.push((
            format!("{kind} with a declared {header} last"),
            written_with_block(&full, ""),
        ));
    }
}

/// What each rendering case was written as before the generic `Doc`, in
/// the same order.
const RENDERED: &[(&str, &str)] = &[
    (
        "review as it is",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: s\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\n---\n\nBody.\n",
    ),
    (
        "review with the unknown block",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: s\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
    ),
    (
        "review with an unknown | last",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: s\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\nnote: |\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "review with an unknown |- last",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: s\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
    ),
    (
        "review with a declared | last",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: |\n  a\n  b\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\n---\n\nBody.\n",
    ),
    (
        "review with a declared |- last",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: |-\n  a\n  b\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\n---\n\nBody.\n",
    ),
    (
        "review with a declared |+ last",
        "---\nid: 2026-07-01-1430-a1b2\nauthor: s\ntarget:\n  kind: change\n  head: s\n  base: s\nstate: submitted\nverdict: request-changes\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:30:00Z\ncreated_commit: s\nimplements: rdm:plan/s\nchange_branch: s\nfollows: |+\n  a\n  b\n\ncomments:\n- id: 1\n  doc:\n    kind: phase\n    stem: s\n  status: open\n  applied_commit: s\n  applied_commit_repo: source\n  anchor:\n    anchor_type: text-quote\n    quote: s\n    prefix: s\n    suffix: s\n  anchor_state: s\n  intended_path: s\n  document: rdm:task/s\n  body: s\n  reply: s\n---\n\nBody.\n",
    ),
];

#[test]
fn a_review_is_written_as_before_for_every_last_value_shape() {
    let mut cases = Vec::new();
    // Without guidance, as the recorded renderings were written.
    let review = Review {
        guidance: None,
        ..full_review()
    };
    rendering_cases_of(&mut cases, "review", &review, |r, v| {
        r.follows = Some(v);
    });
    assert_eq!(cases.len(), RENDERED.len());
    for ((name, written), (expected_name, expected)) in cases.iter().zip(RENDERED) {
        assert_eq!(name, expected_name);
        assert_eq!(written, expected, "{name}");
    }
}

// -- every review file rdm writes --

/// The id of the review [`store_with_a_review`] writes.
const REVIEW_ID: &str = "2026-09-24-1529-c3d4";

/// A store holding project `p` and a submitted review with a comment on
/// task `fix-it`, which is not stored.
fn store_with_a_review() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
    let written_at = "2026-09-24T15:29:00Z".parse().unwrap();
    let review = Document {
        frontmatter: Review {
            id: REVIEW_ID.to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "fix-it".to_string(),
            }),
            state: ReviewState::Submitted,
            verdict: Some(Verdict::Comment),
            created: written_at,
            submitted: Some(written_at),
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments: vec![ReviewComment {
                id: 1,
                doc: None,
                status: ReviewCommentStatus::Open,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: None,
                anchor_state: Some(AnchorState::WholeDocument),
                intended_path: None,
                document: None,
                gating: false,
                body: "Line one.\nLine two.\n".to_string(),
                reply: None,
            }],
        },
        body: "Summary.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut store, "p", REVIEW_ID, &review).unwrap();
    store
}

/// Every file under `dir` in `store`, recursively.
fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<RelPath>) {
    for entry in store.list(dir).unwrap() {
        let path = dir.join(&entry.name).unwrap();
        match entry.kind {
            DirEntryKind::Dir => files_under(store, &path, files),
            DirEntryKind::File => files.push(path),
        }
    }
}

#[test]
fn every_review_file_is_enumerated_classified_and_read_back() {
    let store = store_with_a_review();
    let labels: Vec<String> = kinds()
        .enumerate(&store, REVIEW, Some(ACTIVE), &[("project", "p")])
        .unwrap()
        .into_iter()
        .map(|found| found.at.label())
        .collect();
    assert_eq!(labels, [format!("review/{REVIEW_ID}")]);

    // The kind accounts for every document but `project.md`, each
    // classifies to a document reference the kind accepts, and each
    // renders back from a `Doc` byte for byte.
    let mut enumerated = BTreeSet::new();
    let spec = kinds().kind(REVIEW).unwrap();
    for found in kinds().enumerate(&store, REVIEW, None, &[]).unwrap() {
        let at = &found.at;
        let doc = at.doc_ref();
        assert_eq!(kinds().doc_ref(at.kind(), at.id()), Some(doc.clone()));
        if at.layout() == spec.layouts()[0].name {
            let project = at.var("project").unwrap();
            assert_eq!(kinds().doc_path(&doc, project), Some(found.path.clone()));
        }
        assert!(enumerated.insert(found.path.as_str().to_string()));
    }
    let mut written = Vec::new();
    files_under(&store, &RelPath::new("projects").unwrap(), &mut written);
    for path in &written {
        let content = store.read(path).unwrap();
        assert_eq!(doc_round_trip(&content), content, "{path}");
    }
    let written: BTreeSet<String> = written
        .iter()
        .map(|path| path.as_str().to_string())
        .filter(|path| path.ends_with(".md") && path != "projects/p/project.md")
        .collect();
    assert_eq!(enumerated, written);

    // The typed list returns the same document.
    let listed: Vec<String> = rdm_ext_reviews::io::list_reviews(&store, "p")
        .unwrap()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(listed, [REVIEW_ID]);
}

#[test]
fn the_commit_reference_hook_finds_the_commits_a_review_names() {
    let head = "a".repeat(40);
    let base = "b".repeat(40);
    let applied = "c".repeat(40);
    let text = format!(
        "---\nid: r1\nauthor: a\ntarget:\n  kind: change\n  head: {head}\n  base: {base}\nstate: submitted\nverdict: comment\ncreated: 2026-07-01T00:00:00Z\ncomments:\n- id: 1\n  status: addressed\n  applied_commit: {applied}\n  body: Fixed.\n- id: 2\n  status: addressed\n  applied_commit: {applied}\n  applied_commit_repo: plan\n  body: Fixed in the plan.\n---\n"
    );
    let hook = kinds()
        .kind(REVIEW)
        .unwrap()
        .hooks()
        .commit_refs
        .expect("the review kind declares its commit references");
    let found: Vec<(&str, Option<u32>, String)> = hook(&review_path("p", "r1"), &text)
        .unwrap()
        .into_iter()
        .map(|commit| (commit.field, commit.part, commit.rev))
        .collect();
    // A plan-repo applied commit is not a source-repository commit.
    assert_eq!(
        found,
        [
            ("head", None, head),
            ("base", None, base),
            ("applied_commit", Some(1), applied),
        ]
    );

    let err = hook(&review_path("p", "r1"), "---\nid: [unclosed\n---\n").unwrap_err();
    assert!(!err.to_string().is_empty());
}

// -- tags --

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

/// Writes tags `k, x` on every stored review.
fn tag_every_review(store: &mut MemoryStore) {
    let found = kinds().enumerate(store, REVIEW, None, &[]).unwrap();
    assert!(!found.is_empty());
    for doc in &found {
        let mut parsed = Doc::parse(&store.read(&doc.path).unwrap()).unwrap();
        tags::write(&mut parsed, Some(strings(&["k", "x"]))).unwrap();
        store.write(&doc.path, parsed.render().unwrap()).unwrap();
    }
}

#[test]
fn a_review_accepts_and_preserves_tags() {
    let mut store = store_with_a_review();
    let spec = kinds().kind(REVIEW).unwrap();
    tag_every_review(&mut store);
    for found in kinds().enumerate(&store, REVIEW, None, &[]).unwrap() {
        let text = store.read(&found.path).unwrap();
        let label = found.path.as_str();
        // (a) The kind's typed view accepts it.
        spec.view_check().unwrap()(&found.path, &text)
            .unwrap_or_else(|err| panic!("{label}: {err}"));
        // (b) The kernel reads the tags back.
        assert_eq!(
            tags::read(&Doc::parse(&text).unwrap()).unwrap(),
            Some(strings(&["k", "x"])),
            "{label}"
        );
        // (c) A typed rewrite keeps them, with the same value.
        let rewritten = rewritten(&text);
        assert_eq!(
            tags::read(&Doc::parse(&rewritten).unwrap()).unwrap(),
            Some(strings(&["k", "x"])),
            "{label}:\n{rewritten}"
        );
    }
}

#[test]
fn tag_list_filters_reviews_by_tags() {
    let mut store = store_with_a_review();
    let required = strings(&["k"]);
    assert!(
        tags::list(kinds(), &store, "p", &[], &required)
            .unwrap()
            .is_empty()
    );

    tag_every_review(&mut store);
    let listed: Vec<String> = tags::list(kinds(), &store, "p", &[], &required)
        .unwrap()
        .into_iter()
        .map(|tagged| tagged.doc.label())
        .collect();
    assert_eq!(listed, [format!("review/{REVIEW_ID}")]);
    assert!(
        tags::list(kinds(), &store, "p", &[REVIEW], &strings(&["k", "nope"]))
            .unwrap()
            .is_empty()
    );
}

// -- a malformed file is refused by the kind's view check --

#[test]
fn a_malformed_review_file_is_refused_by_its_view_check() {
    let path = review_path("p", "2026-07-01-1430-a1b2");
    let check = kinds().kind(REVIEW).unwrap().view_check().unwrap();
    assert!(check(&path, CANONICAL).is_ok());
    for (text, bad) in [
        (
            CANONICAL.replace("state: submitted", "state: sideways"),
            "sideways",
        ),
        ("---\nid: [unclosed\n---\n".to_string(), "unclosed"),
    ] {
        let err = check(&path, &text).expect_err(bad);
        assert!(!err.to_string().is_empty(), "{bad}");
    }

    // A change review whose stored head is not a full commit id is refused
    // as loading it would refuse it, with core's error inside.
    let short = CANONICAL.replace(
        "target:\n  kind: task\n  slug: fix-login\n",
        "target:\n  kind: change\n  head: abc\n",
    );
    let err = check(&path, &short).expect_err("a short head");
    assert!(
        matches!(
            err.get_ref().downcast_ref::<CoreError>(),
            Some(CoreError::InvalidStoredChangeRevision { .. })
        ),
        "{err:?}"
    );
}

// -- review targets and references read and render byte for byte as they
// did before review targets got their own type --

#[test]
fn review_reference_frontmatter_renders_back_byte_for_byte() {
    let head = "a".repeat(40);
    let base = "b".repeat(40);
    let change = format!("change/{head}");
    let review = |target: &str, extra: &str, comments: &str| {
        format!(
            "---\nid: 2026-12-11-1200-abcd\nauthor: tester\ntarget:\n{target}state: draft\ncreated: 2026-12-11T12:00:00Z\n{extra}comments:{comments}---\n\nSummary.\n"
        )
    };
    let cases = [
        (
            review("  kind: roadmap\n  roadmap: auth\n", "", " []\n"),
            "roadmap/auth",
        ),
        (
            review(
                "  kind: phase\n  roadmap: auth\n  stem: phase-1-design\n",
                "",
                " []\n",
            ),
            "phase/auth/phase-1-design",
        ),
        (review("  kind: task\n  slug: t\n", "", " []\n"), "task/t"),
        (review("  kind: plan\n  slug: p\n", "", " []\n"), "plan/p"),
        (
            review(
                &format!("  kind: change\n  head: {head}\n  base: {base}\n"),
                "",
                " []\n",
            ),
            change.as_str(),
        ),
        (
            review(&format!("  kind: change\n  head: {head}\n"), "", " []\n"),
            change.as_str(),
        ),
    ];
    for (text, label) in cases {
        let doc = Document::<Review>::parse(&text).unwrap();
        assert_eq!(doc.frontmatter.target.label(), label);
        assert!(doc.frontmatter.implements.is_none());
        assert_eq!(doc.render().unwrap(), text, "{label}");
    }

    // A change review whose `implements` and comment `document` are spelled
    // bare and as a link: both read as plan `p`, and render as links.
    let target = format!("  kind: change\n  head: {head}\n  base: {base}\n");
    let comment = |document: &str| {
        format!(
            "\n- id: 1\n  status: open\n  anchor_state: whole-document\n  document: {document}\n  body: About the plan.\n"
        )
    };
    let bare = review(&target, "implements: plan/p\n", &comment("plan/p"));
    let canonical = review(&target, "implements: rdm:plan/p\n", &comment("rdm:plan/p"));
    for text in [&bare, &canonical] {
        let doc = Document::<Review>::parse(text).unwrap();
        assert_eq!(
            doc.frontmatter.implements.as_ref().map(|i| i.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(
            doc.frontmatter.comments[0]
                .document
                .as_ref()
                .map(|d| d.label()),
            Some("plan/p".to_string())
        );
        assert_eq!(doc.render().unwrap(), canonical);
    }
}

#[test]
fn references_that_name_no_item_are_refused_in_review_frontmatter() {
    let head = "a".repeat(40);
    let review = |implements: &str, document: &str| {
        format!(
            "---\nid: 2026-12-11-1200-abcd\nauthor: tester\ntarget:\n  kind: change\n  head: {head}\nstate: draft\ncreated: 2026-12-11T12:00:00Z\nimplements: {implements}\ncomments:\n- id: 1\n  status: open\n  anchor_state: whole-document\n  document: {document}\n  body: About the plan.\n---\n\nSummary.\n"
        )
    };
    let not_an_item = |raw: &str, kind: &str| {
        format!(
            "'{raw}' is a {kind} reference; expected an item reference like rdm:phase/<roadmap>/<stem>, rdm:task/<slug>, or rdm:plan/<slug>"
        )
    };
    let unknown = |kind: &str, uri: &str| {
        format!(
            "unknown link kind '{kind}' in '{uri}' — expected roadmap, phase, task, plan, review, or src"
        )
    };
    let problem = |err: CoreError| match err {
        CoreError::FrontmatterParse(e) => e.problem().to_string(),
        other => panic!("expected a frontmatter parse error, got {other:?}"),
    };
    for (raw, expected) in [
        ("rdm:review/r1", not_an_item("rdm:review/r1", "review")),
        ("review/r1", not_an_item("review/r1", "review")),
        // One comment of a review is no more an item than the review is,
        // and neither is a review reference that names no comment, or no
        // review: frontmatter is read with no registry, so the review
        // kind's own grammar is not applied to it.
        (
            "rdm:review/r1#c1",
            not_an_item("rdm:review/r1#c1", "review"),
        ),
        ("rdm:review/r1#x", not_an_item("rdm:review/r1#x", "review")),
        ("rdm:review/", not_an_item("rdm:review/", "review")),
        // A kind core does not declare is unknown to it, whether nothing
        // declares it (a typing mistake) or an extension does (`run`).
        ("my-slug", unknown("my-slug", "rdm:my-slug")),
        ("tasks/foo", unknown("tasks", "rdm:tasks/foo")),
        ("rdm:widget/x", unknown("widget", "rdm:widget/x")),
        ("rdm:run/x", unknown("run", "rdm:run/x")),
        ("run/x", unknown("run", "rdm:run/x")),
    ] {
        for (field, text) in [
            ("review implements", review(raw, "plan/p")),
            ("comment document", review("plan/p", raw)),
        ] {
            let err = Document::<Review>::parse(&text).unwrap_err();
            assert_eq!(problem(err), expected, "{field}: {raw}");
        }
    }
}
