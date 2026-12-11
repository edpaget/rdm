use serde::Serialize;
/// Generic document wrapper combining YAML frontmatter with a markdown body.
use serde::de::DeserializeOwned;

use crate::doc::Doc;
use crate::error::{Error, Result};
use crate::frontmatter;
use crate::markdown;

pub use crate::frontmatter::UnknownKeys;

/// The number of lines of `content` that precede `part`, a slice cut out of
/// it — what turns a line counted within the frontmatter into a line of the
/// file.
pub(crate) fn lines_before(content: &str, part: &str) -> u64 {
    let offset = part.as_ptr().addr().saturating_sub(content.as_ptr().addr());
    content
        .get(..offset)
        .map_or(0, |head| head.matches('\n').count() as u64)
}

/// A frontmatter type that names the top-level keys it reads.
///
/// [`Document::parse`] keeps every other top-level key in
/// [`Document::unknown`], so a key rdm does not know survives a rewrite.
pub trait DeclaredKeys {
    /// Every top-level frontmatter key this type reads.
    fn declared_keys() -> &'static [&'static str];
}

/// A document with typed frontmatter and a free-form markdown body: a
/// typed view of a [`Doc`].
///
/// [`Document::parse`] and [`Document::from_doc`] read one from a [`Doc`];
/// [`Document::to_doc`] and [`Document::render`] write it back into one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document<T> {
    /// The parsed frontmatter.
    pub frontmatter: T,
    /// The markdown body content.
    pub body: String,
    /// Top-level frontmatter keys `T` does not declare, kept as their
    /// source text and written back after `T`'s keys.
    ///
    /// A document built in code starts with [`UnknownKeys::default()`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_core::model::{Task, TaskStatus};
    ///
    /// let content = "---\nproject: p\ntitle: T\nstatus: open\npriority: low\n\
    ///                created: 2026-03-14\nowner_tool: 1.10\n---\n\nBody.\n";
    /// let mut doc: Document<Task> = Document::parse(content).unwrap();
    /// assert!(!doc.unknown.is_empty());
    ///
    /// doc.frontmatter.status = TaskStatus::InProgress;
    /// let rendered = doc.render().unwrap();
    /// assert!(rendered.contains("status: in-progress\n"));
    /// assert!(rendered.contains("owner_tool: 1.10\n"));
    /// ```
    pub unknown: UnknownKeys,
}

impl<T> Document<T>
where
    T: DeserializeOwned + DeclaredKeys,
{
    /// Parses a markdown string with YAML frontmatter into a `Document`.
    ///
    /// Top-level frontmatter keys `T` does not declare are kept in
    /// [`Document::unknown`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterMissing`] if the content lacks frontmatter
    /// delimiters, or [`Error::FrontmatterParse`] if the YAML cannot be
    /// deserialized into `T`. The reported line counts from the top of
    /// `content`; no document is named, because a bare string has none.
    pub fn parse(content: &str) -> Result<Self> {
        let (yaml, body) = markdown::split_frontmatter(content)?;
        let (frontmatter, entries) = frontmatter::read_typed_with_entries::<T>(yaml)
            .map_err(|err| Error::FrontmatterParse(err.after_lines(lines_before(content, yaml))))?;
        Ok(Self::view(
            frontmatter,
            Doc::from_parts(entries, body.to_string()),
        ))
    }

    /// Reads `doc` as a document of type `T`: `T` is read from the doc's
    /// entries, and the entries whose keys `T` does not declare are kept in
    /// [`Document::unknown`].
    ///
    /// For a document of every kind, reading the text into a [`Doc`] and
    /// that into a `Document` gives what [`Document::parse`] gives.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::doc::Doc;
    /// use rdm_core::document::Document;
    /// use rdm_core::model::{Task, TaskStatus};
    ///
    /// let content = "---\nproject: p\ntitle: T\nstatus: open\npriority: low\n\
    ///                created: 2026-03-14\nowner_tool: 1.10\n---\n\nBody.\n";
    /// let doc = Doc::parse(content).unwrap();
    /// let task: Document<Task> = Document::from_doc(doc).unwrap();
    /// assert_eq!(task.frontmatter.status, TaskStatus::Open);
    /// assert!(!task.unknown.is_empty());
    /// assert_eq!(task.to_doc().unwrap().render().unwrap(), content);
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the entries cannot be read as
    /// `T`, or if one refers by alias to an anchor no entry defines. The
    /// reported line counts from the top of the document as
    /// [`Doc::render`] writes it, its opening `---` included: for a doc read
    /// from a file in rdm's on-disk format, the line in that file.
    pub fn from_doc(doc: Doc) -> Result<Self> {
        let text = frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
        // The reader is handed a frontmatter without the line break before
        // its closing `---`, as `markdown::split_frontmatter` cuts it.
        let yaml = text.strip_suffix('\n').unwrap_or(&text);
        let frontmatter = frontmatter::from_frontmatter::<T>(yaml)
            .map_err(|err| Error::FrontmatterParse(err.after_lines(1)))?;
        Ok(Self::view(frontmatter, doc))
    }

    /// `frontmatter`, read from `doc`, with the doc's body and the entries
    /// whose keys `T` does not declare.
    fn view(frontmatter: T, doc: Doc) -> Self {
        let (entries, body) = doc.into_parts();
        Document {
            frontmatter,
            body,
            unknown: UnknownKeys::undeclared_in(&entries, T::declared_keys()),
        }
    }
}

impl<T> Document<T>
where
    T: Serialize,
{
    /// Renders the document back to a markdown string with YAML frontmatter.
    ///
    /// The keys of [`Document::unknown`] follow `T`'s, each as it was read.
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the frontmatter cannot be
    /// serialized to YAML, or if an unknown key's value is an alias of an
    /// anchor on one of `T`'s keys, which rdm writes without its anchor.
    pub fn render(&self) -> Result<String> {
        self.to_doc()?.render()
    }

    /// Writes the document into a [`Doc`]: `T`'s keys as rdm writes them,
    /// then the entries of [`Document::unknown`] as they were read, then
    /// the body.
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the frontmatter cannot be
    /// serialized to YAML as a mapping.
    pub fn to_doc(&self) -> Result<Doc> {
        let mut entries =
            frontmatter::serialized_entries(&self.frontmatter).map_err(Error::FrontmatterParse)?;
        entries.extend_from_slice(self.unknown.entries());
        Ok(Doc::from_parts(entries, self.body.clone()))
    }
}

/// Test support for keys rdm does not declare, shared by the tests of the
/// operations that rewrite a document.
#[cfg(test)]
pub(crate) mod unknown_keys_support {
    use crate::store::{RelPath, Store};

    /// Top-level keys no frontmatter type declares, as another tool might
    /// write them.
    pub(crate) const BLOCK: &str =
        "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

    /// Canonical files of every kind: what rdm itself writes.
    pub(crate) const CANONICAL: &[(&str, &str)] = &[
        (
            "project",
            "---\nname: p\ntitle: P\nsource:\n  repo: git@example.com:p.git\n  default_branch: main\n---\n",
        ),
        (
            "roadmap",
            "---\nproject: p\nroadmap: r\ntitle: R\nphases:\n- rdm:phase/r/phase-1-a\n- rdm:phase/r/phase-2-b\npriority: high\ntags:\n- x\n---\n\nSummary.\n",
        ),
        (
            "phase",
            "---\nphase: 1\ntitle: Core valuation\nstatus: done\ncompleted: 2026-03-13\n---\n\n## Context\n\nDetails.\n",
        ),
        (
            "task",
            "---\nproject: p\ntitle: Fix bug\nstatus: open\npriority: high\ncreated: 2026-03-14\ntags:\n- data\n---\n\nDetails.\n",
        ),
        (
            "plan",
            "---\nproject: rdm\nplan: impl\ntitle: Impl\nimplements: rdm:phase/auth/phase-1-design\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-15\n---\n\nBody.\n",
        ),
        (
            "review",
            "---\nid: 2026-07-01-1430-a1b2\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: submitted\nverdict: comment\ncreated: 2026-07-01T14:30:00Z\nsubmitted: 2026-07-01T14:55:00Z\ncomments:\n- id: 1\n  status: open\n  body: |\n    Line one.\n    Line two.\n\n---\n\nSummary.\n",
        ),
        (
            "run",
            "---\nid: r1\nproject: rdm\ndriver: autopilot\nroadmap: auth\nstatus: open\nstarted: 2026-09-24T15:30:12.345Z\nunits: []\n---\n",
        ),
    ];

    /// Where the frontmatter of `content` ends: the start of the line of its
    /// closing `---`.
    fn frontmatter_end(content: &str) -> usize {
        content[3..].find("\n---\n").unwrap() + 4
    }

    /// `content` with [`BLOCK`] added at the end of its frontmatter.
    pub(crate) fn with_unknown_keys(content: &str) -> String {
        let end = frontmatter_end(content);
        format!("{}{BLOCK}{}", &content[..end], &content[end..])
    }

    /// Adds [`BLOCK`] at the end of the frontmatter of the document stored
    /// at `path`.
    pub(crate) fn add_unknown_keys(store: &mut impl Store, path: &RelPath) {
        let content = with_unknown_keys(&store.read(path).unwrap());
        store.write(path, content).unwrap();
    }

    /// The frontmatter of the document stored at `path`, without its
    /// delimiters.
    pub(crate) fn stored_frontmatter(store: &impl Store, path: &RelPath) -> String {
        let content = store.read(path).unwrap();
        content[4..frontmatter_end(&content)].to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::unknown_keys_support::CANONICAL;
    use super::*;
    use crate::model::{
        Phase, PhaseStatus, Plan, PlanStatus, Priority, ReviewTarget, Task, TaskStatus,
    };
    use chrono::NaiveDate;

    #[test]
    fn parse_phase_document() {
        let content = "---\nphase: 1\ntitle: Core valuation\nstatus: done\ncompleted: 2026-03-13\n---\n\n## Context\n\nSome details.\n";
        let doc: Document<Phase> = Document::parse(content).unwrap();
        assert_eq!(doc.frontmatter.phase, 1);
        assert_eq!(doc.frontmatter.title, "Core valuation");
        assert_eq!(doc.frontmatter.status, PhaseStatus::Done);
        assert_eq!(
            doc.frontmatter.completed,
            Some(NaiveDate::from_ymd_opt(2026, 3, 13).unwrap())
        );
        assert_eq!(doc.body, "## Context\n\nSome details.\n");
    }

    #[test]
    fn parse_task_document() {
        let content = "---\nproject: fbm\ntitle: Fix bug\nstatus: open\npriority: high\ncreated: 2026-03-14\ntags:\n- data\n---\n\nDetails.\n";
        let doc: Document<Task> = Document::parse(content).unwrap();
        assert_eq!(doc.frontmatter.project, "fbm");
        assert_eq!(doc.frontmatter.status, TaskStatus::Open);
        assert_eq!(doc.frontmatter.priority, Priority::High);
        assert_eq!(doc.frontmatter.tags, Some(vec!["data".to_string()]));
    }

    #[test]
    fn render_phase_document() {
        let doc = Document {
            frontmatter: Phase {
                phase: 1,
                title: "Core valuation".to_string(),
                status: PhaseStatus::Done,
                tags: None,
                completed: Some(NaiveDate::from_ymd_opt(2026, 3, 13).unwrap()),
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: None,
                gate_override: None,
            },
            body: "## Context\n\nDetails.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        assert!(rendered.starts_with("---\n"));
        assert!(rendered.contains("phase: 1"));
        assert!(rendered.contains("status: done"));
        assert!(rendered.contains("## Context"));
    }

    #[test]
    fn parse_render_round_trip() {
        let original = Document {
            frontmatter: Phase {
                phase: 2,
                title: "Keeper service".to_string(),
                status: PhaseStatus::NotStarted,
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: None,
                gate_override: None,
            },
            body: "Body text.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let rendered = original.render().unwrap();
        let parsed: Document<Phase> = Document::parse(&rendered).unwrap();
        assert_eq!(parsed.frontmatter, original.frontmatter);
        assert_eq!(parsed.body, original.body);
    }

    #[test]
    fn parse_render_plan_round_trip() {
        // Every field populated (including `supersedes`) so the `rdm:` serde
        // shim is exercised in BOTH directions.
        let original = Document {
            frontmatter: Plan {
                project: "rdm".to_string(),
                plan: "impl-auth-v2".to_string(),
                title: "Auth implementation, second attempt".to_string(),
                implements: ReviewTarget::Phase {
                    roadmap: "auth".to_string(),
                    stem: "phase-1-design".to_string(),
                },
                supersedes: Some(ReviewTarget::Plan {
                    slug: "impl-auth-v1".to_string(),
                }),
                status: PlanStatus::ChangesRequested,
                created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
                updated: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
            },
            body: "## Approach\n\nDetails.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let rendered = original.render().unwrap();
        // The canonical `rdm:`-prefixed URI form, not a tagged mapping.
        assert!(rendered.contains("implements: rdm:phase/auth/phase-1-design"));
        assert!(rendered.contains("supersedes: rdm:plan/impl-auth-v1"));
        assert!(rendered.contains("status: changes-requested"));

        let parsed: Document<Plan> = Document::parse(&rendered).unwrap();
        assert_eq!(parsed.frontmatter, original.frontmatter);
        assert_eq!(parsed.body, original.body);
    }

    #[test]
    fn parse_plan_document_accepts_a_bare_item_ref() {
        // Hand-edited files may omit the `rdm:` scheme prefix.
        let content = "---\nproject: rdm\nplan: impl-auth\ntitle: Auth plan\nimplements: task/fix-login\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\n---\n\nBody.\n";
        let doc: Document<Plan> = Document::parse(content).unwrap();
        assert_eq!(
            doc.frontmatter.implements,
            ReviewTarget::Task {
                slug: "fix-login".to_string()
            }
        );
        assert_eq!(doc.frontmatter.supersedes, None);
        assert_eq!(doc.frontmatter.status, PlanStatus::Draft);
        // ...and it is re-serialized in the canonical form regardless.
        assert!(
            doc.render()
                .unwrap()
                .contains("implements: rdm:task/fix-login")
        );
    }

    #[test]
    fn parse_plan_document_rejects_a_code_reference() {
        let content = "---\nproject: rdm\nplan: impl-auth\ntitle: Auth plan\nimplements: rdm:src/main.rs\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\n---\n\nBody.\n";
        assert!(Document::<Plan>::parse(content).is_err());
    }

    #[test]
    fn parse_missing_frontmatter() {
        let content = "No frontmatter here.";
        let result = Document::<Phase>::parse(content);
        assert!(result.is_err());
    }

    // -- Review document tests --

    use crate::model::{
        Anchor, CommentDoc, CommentDocKind, Review, ReviewComment, ReviewCommentStatus,
        ReviewState, Verdict,
    };
    use chrono::{TimeZone, Utc};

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
            ReviewTarget::Phase {
                roadmap: "comments-and-llm-edits".to_string(),
                stem: "core-review-model".to_string(),
            }
        );
        assert_eq!(review.state, ReviewState::Submitted);
        assert_eq!(review.verdict, Some(Verdict::RequestChanges));
        assert_eq!(
            review.created,
            Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap()
        );
        assert_eq!(
            review.submitted,
            Some(Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap())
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
            ReviewTarget::Roadmap {
                roadmap: "comments-and-llm-edits".to_string()
            }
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
            ReviewTarget::Phase {
                roadmap: "renamed-away".to_string(),
                stem: "phase-9-gone".to_string(),
            }
        );
    }

    #[test]
    fn render_review_document_round_trip() {
        let original = Document {
            frontmatter: Review {
                id: "2026-07-01-1430-a1b2".to_string(),
                author: "ed.paget@gmail.com".to_string(),
                target: ReviewTarget::Phase {
                    roadmap: "comments-and-llm-edits".to_string(),
                    stem: "core-review-model".to_string(),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: Some(Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
                created_commit: Some("a1b2c3d".to_string()),
                comments: vec![
                    ReviewComment {
                        anchor_state: None,
                        intended_path: None,
                        document: None,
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
                        document: Some(ReviewTarget::Plan {
                            slug: "review-model-plan".to_string(),
                        }),
                        id: 2,
                        doc: Some(CommentDoc {
                            kind: CommentDocKind::Phase,
                            stem: "phase-2-ops".to_string(),
                        }),
                        status: ReviewCommentStatus::Addressed,
                        applied_commit: Some("beefcafe".to_string()),
                        applied_commit_repo: Some(crate::model::CommitRepo::Source),
                        anchor: None,
                        body: "Whole-document comment.".to_string(),
                        reply: Some("Addressed.".to_string()),
                    },
                ],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: "Overall summary.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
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

    #[test]
    fn render_review_document_omits_absent_optionals() {
        let doc = Document {
            frontmatter: Review {
                id: "2026-07-01-0900-c3d4".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Task {
                    slug: "fix-login".to_string(),
                },
                state: ReviewState::Draft,
                verdict: None,
                created: Utc.with_ymd_and_hms(2026, 7, 1, 9, 0, 0).unwrap(),
                submitted: None,
                created_commit: None,
                comments: vec![],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        assert!(!rendered.contains("verdict"));
        assert!(!rendered.contains("submitted"));
        assert!(!rendered.contains("created_commit"));
    }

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
        let read = Document::<T>::parse(&rendered)
            .unwrap_or_else(|err| panic!("{what}: {err}\n{rendered}"));
        assert_eq!(&read, doc, "{what}\n{rendered}");
    }

    #[test]
    fn a_task_with_awkward_strings_reads_back_as_written() {
        for s in awkward_strings() {
            let doc = Document {
                frontmatter: Task {
                    project: "p".to_string(),
                    title: s.clone(),
                    status: TaskStatus::Open,
                    priority: Priority::High,
                    created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
                    tags: Some(vec![s.clone(), "z".to_string()]),
                    completed: None,
                    commit: Some("abc123".to_string()),
                    review_sha: None,
                    review_branch: None,
                    started_head: None,
                    close_reason: None,
                    gate_override: None,
                },
                body: "Body.\n".to_string(),
                unknown: crate::document::UnknownKeys::default(),
            };
            assert_written_then_read(&doc, &format!("task title and tag {s:?}"));
        }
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
                    created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                    submitted: Some(Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
                    created_commit: Some(s.clone()),
                    comments,
                    implements: None,
                    change_branch: Some(s.clone()),
                    follows: Some(s.clone()),
                },
                body: "Summary.\n".to_string(),
                unknown: crate::document::UnknownKeys::default(),
            };
            assert_written_then_read(&doc, &format!("review strings {s:?}"));
        }
    }

    #[test]
    fn a_run_with_awkward_strings_reads_back_as_written() {
        use crate::model::{Effort, Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit};

        let started = Utc.with_ymd_and_hms(2026, 9, 24, 15, 30, 12).unwrap();
        let round = |s: &str, provider: Option<&str>| RunRound {
            step: s.to_string(),
            model: s.to_string(),
            effort: Effort::High,
            round: 1,
            provider: provider.map(str::to_string),
        };
        let unit = |name: &str, outcome: &str, rounds: Vec<RunRound>| RunUnit {
            unit: name.to_string(),
            attempt: 1,
            started,
            ended: Some(started),
            outcome: Some(outcome.to_string()),
            rounds,
        };
        for s in awkward_strings() {
            // The first unit's rounds put the string in `step`, `model` and
            // `provider`, one round without a provider; the last unit's
            // round, with the string as its provider, ends the frontmatter.
            let units = vec![
                unit(&s, &s, vec![round(&s, Some(&s)), round(&s, None)]),
                unit("phase-2-last", "reviewed", vec![round(&s, Some(&s))]),
            ];
            for target in [RunTarget::Roadmap(s.clone()), RunTarget::Task(s.clone())] {
                let doc = Document {
                    frontmatter: Run {
                        id: s.clone(),
                        project: "rdm".to_string(),
                        driver: RunDriver::Autopilot,
                        target,
                        session_uuid: Some(s.clone()),
                        args: Some(s.clone()),
                        status: RunStatus::Closed,
                        started,
                        ended: Some(started),
                        stop_reason: Some(s.clone()),
                        units: units.clone(),
                    },
                    body: String::new(),
                    unknown: crate::document::UnknownKeys::default(),
                };
                assert_written_then_read(&doc, &format!("run strings {s:?}"));
            }
        }
    }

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
            unknown: crate::document::UnknownKeys::default(),
        };
        let first = doc.render().unwrap();
        let read =
            Document::<T>::parse(&first).unwrap_or_else(|err| panic!("{what}: {err}\n{first}"));
        assert_eq!(read, doc, "{what}\n{first}");
        let second = read.render().unwrap();
        assert_eq!(second, first, "{what}: written a second time");
    }

    #[test]
    fn a_phase_is_read_back_whole_and_written_the_same_twice() {
        use crate::model::{Difficulty, GateOverride, ModelTier};

        for s in strings_for_every_position() {
            // `blocked_reason` is the last value.
            let phase = Phase {
                phase: 3,
                title: s.clone(),
                status: PhaseStatus::Blocked,
                tags: Some(vec![s.clone(), "z".to_string()]),
                completed: Some(NaiveDate::from_ymd_opt(2026, 3, 13).unwrap()),
                commit: Some(s.clone()),
                review_sha: Some(s.clone()),
                review_branch: Some(s.clone()),
                started_head: Some(s.clone()),
                difficulty: Some(Difficulty::Hard),
                model: Some(ModelTier::Large),
                blocked_reason: Some(s.clone()),
                gate_override: None,
            };
            let overridden = Phase {
                gate_override: Some(GateOverride {
                    reason: s.clone(),
                    actor: s.clone(),
                    at: NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
                }),
                ..phase.clone()
            };
            assert_stable(phase, "Body.\n", &format!("phase {s:?}"));
            assert_stable(overridden, "Body.\n", &format!("overridden phase {s:?}"));
        }
    }

    #[test]
    fn a_task_is_read_back_whole_and_written_the_same_twice() {
        for s in strings_for_every_position() {
            // `close_reason` is the last value.
            let task = Task {
                project: "p".to_string(),
                title: s.clone(),
                status: TaskStatus::WontFix,
                priority: Priority::High,
                created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
                tags: Some(vec![s.clone()]),
                completed: None,
                commit: Some(s.clone()),
                review_sha: Some(s.clone()),
                review_branch: Some(s.clone()),
                started_head: Some(s.clone()),
                close_reason: Some(s.clone()),
                gate_override: None,
            };
            assert_stable(task, "Body.\n", &format!("task {s:?}"));
        }
    }

    #[test]
    fn a_roadmap_and_a_project_are_read_back_whole_and_written_the_same_twice() {
        use crate::model::{Project, Roadmap, Source};

        for s in strings_for_every_position() {
            // The last tag is the last value.
            let roadmap = Roadmap {
                project: "p".to_string(),
                roadmap: "r".to_string(),
                title: s.clone(),
                phases: vec!["phase-1-a".to_string(), s.clone()],
                dependencies: Some(vec![s.clone()]),
                priority: Some(Priority::Low),
                tags: Some(vec!["a".to_string(), s.clone()]),
            };
            assert_stable(roadmap, "Body.\n", &format!("roadmap {s:?}"));

            // `default_branch` is the last value.
            let project = Project {
                name: "p".to_string(),
                title: s.clone(),
                source: Some(Source {
                    repo: s.clone(),
                    default_branch: Some(s.clone()),
                }),
            };
            assert_stable(project, "", &format!("project {s:?}"));
        }
    }

    #[test]
    fn a_plan_is_read_back_whole_and_written_the_same_twice() {
        for s in strings_for_every_position() {
            let plan = Plan {
                project: "p".to_string(),
                plan: "impl".to_string(),
                title: s.clone(),
                implements: ReviewTarget::Phase {
                    roadmap: "r".to_string(),
                    stem: "phase-1-a".to_string(),
                },
                supersedes: Some(ReviewTarget::Plan {
                    slug: "old".to_string(),
                }),
                status: PlanStatus::Approved,
                created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
                updated: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
            };
            assert_stable(plan, "Body.\n", &format!("plan {s:?}"));
        }
    }

    #[test]
    fn a_review_is_read_back_whole_and_written_the_same_twice() {
        use crate::model::{AnchorState, CommitRepo};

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
                    document: Some(ReviewTarget::Phase {
                        roadmap: "r".to_string(),
                        stem: "phase-1-a".to_string(),
                    }),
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
                created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: Some(Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
                created_commit: Some(s.clone()),
                implements: Some(ReviewTarget::Plan {
                    slug: "impl".to_string(),
                }),
                change_branch: Some(s.clone()),
                follows: Some(s.clone()),
                comments,
            };
            assert_stable(review, "Summary.\n", &format!("review {s:?}"));
        }
    }

    #[test]
    fn a_run_is_read_back_whole_and_written_the_same_twice() {
        use crate::model::{Effort, Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit};

        let started = Utc.with_ymd_and_hms(2026, 9, 24, 15, 30, 12).unwrap();
        for s in strings_for_every_position() {
            let round = |provider: Option<String>| RunRound {
                step: s.clone(),
                model: s.clone(),
                effort: Effort::Xhigh,
                round: 2,
                provider,
            };
            // The last unit's last round has a provider, so its `provider`
            // is the last value; the round before it has none.
            let run = Run {
                id: s.clone(),
                project: "rdm".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap(s.clone()),
                session_uuid: Some(s.clone()),
                args: Some(s.clone()),
                status: RunStatus::Closed,
                started,
                ended: Some(started),
                stop_reason: Some(s.clone()),
                units: vec![RunUnit {
                    unit: s.clone(),
                    attempt: 2,
                    started,
                    ended: Some(started),
                    outcome: Some(s.clone()),
                    rounds: vec![round(None), round(Some(s.clone()))],
                }],
            };
            // A unit with no rounds: its `outcome` is the last value.
            let without_rounds = Run {
                units: vec![RunUnit {
                    rounds: vec![],
                    ..run.units[0].clone()
                }],
                ..run.clone()
            };
            // Nothing follows `stop_reason` but an empty list.
            let without_units = Run {
                target: RunTarget::Task(s.clone()),
                units: vec![],
                ..run.clone()
            };
            assert_stable(run, "", &format!("run {s:?}"));
            assert_stable(without_rounds, "", &format!("run without rounds {s:?}"));
            assert_stable(without_units, "", &format!("run without units {s:?}"));
        }
    }

    // -- a document with no unknown keys is written as before --
    //
    // Pinned against the writer as it stood before unknown keys were kept:
    // each input is read and written once, and the text written must be
    // exactly the one given.

    /// `content` read as a `T` and written back.
    fn rewritten<T>(content: &str) -> String
    where
        T: Serialize + DeserializeOwned + DeclaredKeys,
    {
        Document::<T>::parse(content)
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
            .render()
            .unwrap()
    }

    /// `content`, a document of `kind`, read and written back.
    fn rewritten_as(kind: &str, content: &str) -> String {
        use crate::model::{Project, Roadmap, Run};
        match kind {
            "project" => rewritten::<Project>(content),
            "roadmap" => rewritten::<Roadmap>(content),
            "phase" => rewritten::<Phase>(content),
            "task" => rewritten::<Task>(content),
            "plan" => rewritten::<Plan>(content),
            "review" => rewritten::<Review>(content),
            "run" => rewritten::<Run>(content),
            other => panic!("no such kind {other}"),
        }
    }

    #[test]
    fn a_canonical_document_without_unknown_keys_is_written_byte_for_byte() {
        for (kind, content) in CANONICAL {
            assert_eq!(&rewritten_as(kind, content), content, "{kind}");
        }
    }

    #[test]
    fn a_document_without_unknown_keys_is_written_as_before() {
        // Keys out of order, single-quoted strings, flow lists, explicit
        // nulls, and a block scalar ending the frontmatter with and without
        // the empty line after it.
        let cases: &[(&str, &str, &str)] = &[
            (
                "project",
                "---\ntitle: 'P'\nname: p\n---\n\nBody.\n",
                "---\nname: p\ntitle: P\n---\n\nBody.\n",
            ),
            (
                "roadmap",
                "---\ntitle: 'R'\nroadmap: r\nproject: p\nphases: [phase-1-a]\ntags: [a, b]\ndependencies: ~\n---\n\nSummary.\n",
                "---\nproject: p\nroadmap: r\ntitle: R\nphases:\n- rdm:phase/r/phase-1-a\ntags:\n- a\n- b\n---\n\nSummary.\n",
            ),
            (
                "phase",
                "---\nstatus: in-progress\nphase: 2\ntitle: 'Keeper: service'\ntags: [a, b]\ncommit: ~\nblocked_reason: |\n  waiting\n  on x\n---\n\nBody.\n",
                "---\nphase: 2\ntitle: \"Keeper: service\"\nstatus: in-progress\ntags:\n- a\n- b\nblocked_reason: |-\n  waiting\n  on x\n---\n\nBody.\n",
            ),
            (
                "task",
                "---\ntitle: 'Fix it'\nproject: p\npriority: low\nstatus: done\ncreated: 2026-03-14\ntags: ~\nclose_reason: |\n  done here\n\n---\n\nDetails.\n",
                "---\nproject: p\ntitle: Fix it\nstatus: done\npriority: low\ncreated: 2026-03-14\nclose_reason: |\n  done here\n\n---\n\nDetails.\n",
            ),
            (
                "plan",
                "---\nplan: impl\nproject: rdm\nstatus: approved\nimplements: task/fix-login\ntitle: 'Impl'\nupdated: 2026-03-15\ncreated: 2026-03-14\n---\n\nBody.\n",
                "---\nproject: rdm\nplan: impl\ntitle: Impl\nimplements: rdm:task/fix-login\nstatus: approved\ncreated: 2026-03-14\nupdated: 2026-03-15\n---\n\nBody.\n",
            ),
            (
                "review",
                "---\nauthor: 'ed'\nid: 2026-07-01-1430-a1b2\ntarget: {kind: task, slug: fix-login}\nstate: draft\ncreated: 2026-07-01T14:30:00Z\nverdict: ~\ncomments:\n  - id: 1\n    status: open\n    body: |\n      Line one.\n---\n\nSummary.\n",
                "---\nid: 2026-07-01-1430-a1b2\nauthor: ed\ntarget:\n  kind: task\n  slug: fix-login\nstate: draft\ncreated: 2026-07-01T14:30:00Z\ncomments:\n- id: 1\n  status: open\n  body: Line one.\n---\n\nSummary.\n",
            ),
            (
                "run",
                "---\nproject: rdm\nid: 'r1'\ntask: fix\ndriver: autopilot\nstatus: closed\nstarted: 2026-09-24T15:30:12.345Z\nended: 2026-09-24T16:00:00Z\nstop_reason: |\n  done\n---\n",
                "---\nid: r1\nproject: rdm\ndriver: autopilot\ntask: fix\nstatus: closed\nstarted: 2026-09-24T15:30:12.345Z\nended: 2026-09-24T16:00:00Z\nstop_reason: done\nunits: []\n---\n",
            ),
        ];
        for (kind, content, expected) in cases {
            assert_eq!(&rewritten_as(kind, content), expected, "{kind}");
        }
    }

    // -- keys rdm does not declare are kept through a rewrite --

    /// `content`, a document rdm wrote, with `block` added at the end of its
    /// frontmatter.
    fn with_block(content: &str, block: &str) -> String {
        let close = content[3..].find("\n---\n").unwrap() + 4;
        format!("{}{block}{}", &content[..close], &content[close..])
    }

    /// The frontmatter of `content` as the reader reads it.
    fn frontmatter_value(content: &str) -> serde_json::Value {
        let (yaml, _) = markdown::split_frontmatter(content).unwrap();
        frontmatter::from_str(yaml).unwrap()
    }

    /// Every value of the AC fixture, one top-level key each, in a form
    /// another tool might have written: numbers and words a YAML reader
    /// would retype, quoting, a flow list and a block mapping with a block
    /// scalar ending the frontmatter.
    const UNKNOWN_BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\n\
        when: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
        meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

    fn task_document() -> Document<Task> {
        Document {
            frontmatter: Task {
                project: "p".to_string(),
                title: "Fix bug".to_string(),
                status: TaskStatus::Open,
                priority: Priority::High,
                created: NaiveDate::from_ymd_opt(2026, 3, 14).unwrap(),
                tags: Some(vec!["data".to_string()]),
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: "Details.\n".to_string(),
            unknown: UnknownKeys::default(),
        }
    }

    #[test]
    fn an_unknown_value_is_written_back_as_its_source_text() {
        let declared = task_document();
        let content = with_block(&declared.render().unwrap(), UNKNOWN_BLOCK);
        let mut doc = Document::<Task>::parse(&content).unwrap();
        assert_eq!(doc.frontmatter, declared.frontmatter);
        assert!(!doc.unknown.is_empty());

        doc.frontmatter.status = TaskStatus::InProgress;
        let mutated = Document {
            unknown: UnknownKeys::default(),
            ..doc.clone()
        };
        assert_eq!(
            doc.render().unwrap(),
            with_block(&mutated.render().unwrap(), UNKNOWN_BLOCK)
        );
    }

    #[test]
    fn each_unknown_spelling_alone_is_written_back_as_its_source_text() {
        let declared = task_document().render().unwrap();
        for entry in [
            "ver: 1.10\n",
            "sci: 1e3\n",
            "sha_like: 0123456\n",
            "flag: yes\n",
            "when: 2026-03-14\n",
            "dq: \"quoted: string\"\n",
            "sq: 'it''s quoted'\n",
            "pair: [x, y]\n",
            "meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n",
        ] {
            let content = with_block(&declared, entry);
            let doc = Document::<Task>::parse(&content).unwrap();
            assert_eq!(doc.render().unwrap(), content, "{entry:?}");
        }
    }

    /// Writes `full`, a frontmatter with every field set, with
    /// [`UNKNOWN_BLOCK`] added, reads it, changes a declared field with
    /// `mutate` and writes it again: the declared keys are written as rdm
    /// writes them, and the block follows them unchanged.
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

    /// One frontmatter of every kind rdm stores, each with every field set.
    struct FullFixtures {
        project: crate::model::Project,
        roadmap: crate::model::Roadmap,
        phase: Phase,
        task: Task,
        plan: Plan,
        review: Review,
        run: crate::model::Run,
    }

    /// The fully populated fixture of every kind.
    fn full_fixtures() -> FullFixtures {
        use crate::model::{
            AnchorState, CommitRepo, Difficulty, Effort, GateOverride, ModelTier, Project, Roadmap,
            Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit, Source,
        };

        let date = NaiveDate::from_ymd_opt(2026, 3, 14).unwrap();
        let at = Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap();
        let s = || "s".to_string();
        let gate = || {
            Some(GateOverride {
                reason: s(),
                actor: s(),
                at: date,
            })
        };

        let project = Project {
            name: "p".to_string(),
            title: s(),
            source: Some(Source {
                repo: s(),
                default_branch: Some(s()),
            }),
        };

        let roadmap = Roadmap {
            project: "p".to_string(),
            roadmap: "r".to_string(),
            title: s(),
            phases: vec!["phase-1-a".to_string()],
            dependencies: Some(vec![s()]),
            priority: Some(Priority::Low),
            tags: Some(vec![s()]),
        };

        let phase = Phase {
            phase: 3,
            title: s(),
            status: PhaseStatus::Reviewed,
            tags: Some(vec![s()]),
            completed: Some(date),
            commit: Some(s()),
            review_sha: Some(s()),
            review_branch: Some(s()),
            started_head: Some(s()),
            difficulty: Some(Difficulty::Hard),
            model: Some(ModelTier::Large),
            blocked_reason: Some(s()),
            gate_override: gate(),
        };

        let task = Task {
            project: "p".to_string(),
            title: s(),
            status: TaskStatus::Reviewed,
            priority: Priority::High,
            created: date,
            tags: Some(vec![s()]),
            completed: Some(date),
            commit: Some(s()),
            review_sha: Some(s()),
            review_branch: Some(s()),
            started_head: Some(s()),
            close_reason: Some(s()),
            gate_override: gate(),
        };

        let plan = Plan {
            project: "p".to_string(),
            plan: "impl".to_string(),
            title: s(),
            implements: ReviewTarget::Task { slug: s() },
            supersedes: Some(ReviewTarget::Plan { slug: s() }),
            status: PlanStatus::Draft,
            created: date,
            updated: date,
        };

        let review = Review {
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
                document: Some(ReviewTarget::Task { slug: s() }),
                body: s(),
                reply: Some(s()),
            }],
            implements: Some(ReviewTarget::Plan { slug: s() }),
            change_branch: Some(s()),
            follows: Some(s()),
        };

        let run = Run {
            id: "r1".to_string(),
            project: "p".to_string(),
            driver: RunDriver::Autopilot,
            target: RunTarget::Roadmap(s()),
            session_uuid: Some(s()),
            args: Some(s()),
            status: RunStatus::Open,
            started: at,
            ended: Some(at),
            stop_reason: Some(s()),
            units: vec![RunUnit {
                unit: s(),
                attempt: 1,
                started: at,
                ended: Some(at),
                outcome: Some(s()),
                rounds: vec![RunRound {
                    step: s(),
                    model: s(),
                    effort: Effort::High,
                    round: 1,
                    provider: Some(s()),
                }],
            }],
        };
        FullFixtures {
            project,
            roadmap,
            phase,
            task,
            plan,
            review,
            run,
        }
    }

    #[test]
    fn an_unknown_key_is_kept_through_a_rewrite_for_every_kind() {
        use crate::model::{Run, RunStatus, RunTarget};

        let s = || "s".to_string();
        let FullFixtures {
            project,
            roadmap,
            phase,
            task,
            plan,
            review,
            run,
        } = full_fixtures();
        assert_unknown_kept_through_a_rewrite(project, |p| p.title = "New".to_string(), "project");
        assert_unknown_kept_through_a_rewrite(
            roadmap,
            |r| r.priority = Some(Priority::High),
            "roadmap",
        );
        assert_unknown_kept_through_a_rewrite(phase, |p| p.status = PhaseStatus::Done, "phase");
        assert_unknown_kept_through_a_rewrite(task, |t| t.status = TaskStatus::Done, "task");
        assert_unknown_kept_through_a_rewrite(plan, |p| p.status = PlanStatus::Approved, "plan");
        assert_unknown_kept_through_a_rewrite(
            review,
            |r| r.state = ReviewState::Addressed,
            "review",
        );
        assert_unknown_kept_through_a_rewrite(
            run.clone(),
            |r| r.status = RunStatus::Closed,
            "run on a roadmap",
        );
        let on_a_task = Run {
            target: RunTarget::Task(s()),
            ..run
        };
        assert_unknown_kept_through_a_rewrite(
            on_a_task,
            |r| r.status = RunStatus::Closed,
            "run on a task",
        );
    }

    // -- what every kind is written as --
    //
    // Pinned before documents were read and written through the generic
    // `Doc`: each text expected here is what rdm wrote before that change.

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
    /// an unknown `|` and `|-` block scalar last, and — when `set_last`
    /// gives the kind a string as its last value — with a declared `|`,
    /// `|-` and `|+` block scalar last.
    fn rendering_cases_of<T>(
        cases: &mut Vec<(String, String)>,
        kind: &str,
        full: &T,
        set_last: Option<fn(&mut T, String)>,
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
        let Some(set_last) = set_last else {
            return;
        };
        for (header, value) in [("|", "a\nb\n"), ("|-", "a\nb"), ("|+", "a\nb\n\n")] {
            let mut full = full.clone();
            set_last(&mut full, value.to_string());
            cases.push((
                format!("{kind} with a declared {header} last"),
                written_with_block(&full, ""),
            ));
        }
    }

    /// Every case of every kind, named. A plan's last value is a date, so
    /// it has no declared block scalar case; a phase's and a task's is one
    /// once their gate override is cleared.
    fn rendering_cases() -> Vec<(String, String)> {
        let FullFixtures {
            project,
            roadmap,
            phase,
            task,
            plan,
            review,
            run,
        } = full_fixtures();
        let mut cases = Vec::new();
        rendering_cases_of(
            &mut cases,
            "project",
            &project,
            Some(|p, v| p.source.as_mut().unwrap().default_branch = Some(v)),
        );
        rendering_cases_of(
            &mut cases,
            "roadmap",
            &roadmap,
            Some(|r, v| *r.tags.as_mut().unwrap().last_mut().unwrap() = v),
        );
        rendering_cases_of(
            &mut cases,
            "phase",
            &phase,
            Some(|p, v| {
                p.gate_override = None;
                p.blocked_reason = Some(v);
            }),
        );
        rendering_cases_of(
            &mut cases,
            "task",
            &task,
            Some(|t, v| {
                t.gate_override = None;
                t.close_reason = Some(v);
            }),
        );
        rendering_cases_of(&mut cases, "plan", &plan, None);
        rendering_cases_of(
            &mut cases,
            "review",
            &review,
            Some(|r, v| r.follows = Some(v)),
        );
        rendering_cases_of(
            &mut cases,
            "run",
            &run,
            Some(|r, v| r.units[0].rounds[0].provider = Some(v)),
        );
        cases
    }

    /// What each of [`rendering_cases`] was written as before the generic
    /// `Doc`, in the same order.
    const RENDERED: &[(&str, &str)] = &[
        (
            "project as it is",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\n---\n\nBody.\n",
        ),
        (
            "project with the unknown block",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "project with an unknown | last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "project with an unknown |- last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "project with a declared | last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: |\n    a\n    b\n\n---\n\nBody.\n",
        ),
        (
            "project with a declared |- last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: |-\n    a\n    b\n---\n\nBody.\n",
        ),
        (
            "project with a declared |+ last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: |+\n    a\n    b\n\n\n---\n\nBody.\n",
        ),
        (
            "roadmap as it is",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\n---\n\nBody.\n",
        ),
        (
            "roadmap with the unknown block",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "roadmap with an unknown | last",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "roadmap with an unknown |- last",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- s\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "roadmap with a declared | last",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- |\n  a\n  b\n\n---\n\nBody.\n",
        ),
        (
            "roadmap with a declared |- last",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- |-\n  a\n  b\n---\n\nBody.\n",
        ),
        (
            "roadmap with a declared |+ last",
            "---\nproject: p\nroadmap: r\ntitle: s\nphases:\n- rdm:phase/r/phase-1-a\ndependencies:\n- rdm:roadmap/s\npriority: low\ntags:\n- |+\n  a\n  b\n\n\n---\n\nBody.\n",
        ),
        (
            "phase as it is",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\n---\n\nBody.\n",
        ),
        (
            "phase with the unknown block",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "phase with an unknown | last",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "phase with an unknown |- last",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "phase with a declared | last",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: |\n  a\n  b\n\n---\n\nBody.\n",
        ),
        (
            "phase with a declared |- last",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: |-\n  a\n  b\n---\n\nBody.\n",
        ),
        (
            "phase with a declared |+ last",
            "---\nphase: 3\ntitle: s\nstatus: reviewed\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\ndifficulty: hard\nmodel: large\nblocked_reason: |+\n  a\n  b\n\n\n---\n\nBody.\n",
        ),
        (
            "task as it is",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\n---\n\nBody.\n",
        ),
        (
            "task with the unknown block",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "task with an unknown | last",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "task with an unknown |- last",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: s\ngate_override:\n  reason: s\n  actor: s\n  at: 2026-03-14\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "task with a declared | last",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: |\n  a\n  b\n\n---\n\nBody.\n",
        ),
        (
            "task with a declared |- last",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: |-\n  a\n  b\n---\n\nBody.\n",
        ),
        (
            "task with a declared |+ last",
            "---\nproject: p\ntitle: s\nstatus: reviewed\npriority: high\ncreated: 2026-03-14\ntags:\n- s\ncompleted: 2026-03-14\ncommit: s\nreview_sha: s\nreview_branch: s\nstarted_head: s\nclose_reason: |+\n  a\n  b\n\n\n---\n\nBody.\n",
        ),
        (
            "plan as it is",
            "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\n---\n\nBody.\n",
        ),
        (
            "plan with the unknown block",
            "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "plan with an unknown | last",
            "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "plan with an unknown |- last",
            "---\nproject: p\nplan: impl\ntitle: s\nimplements: rdm:task/s\nsupersedes: rdm:plan/s\nstatus: draft\ncreated: 2026-03-14\nupdated: 2026-03-14\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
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
        (
            "run as it is",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: s\n---\n\nBody.\n",
        ),
        (
            "run with the unknown block",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: s\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "run with an unknown | last",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: s\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "run with an unknown |- last",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: s\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "run with a declared | last",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: |\n      a\n      b\n\n---\n\nBody.\n",
        ),
        (
            "run with a declared |- last",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: |-\n      a\n      b\n---\n\nBody.\n",
        ),
        (
            "run with a declared |+ last",
            "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nsession_uuid: s\nargs: s\nstatus: open\nstarted: 2026-07-01T14:30:00Z\nended: 2026-07-01T14:30:00Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:30:00Z\n  ended: 2026-07-01T14:30:00Z\n  outcome: s\n  rounds:\n  - step: s\n    model: s\n    effort: high\n    round: 1\n    provider: |+\n      a\n      b\n\n\n---\n\nBody.\n",
        ),
    ];

    #[test]
    fn rendering_is_unchanged_for_every_kind_and_every_last_value_shape() {
        let cases = rendering_cases();
        assert_eq!(cases.len(), RENDERED.len());
        for ((name, written), (expected_name, expected)) in cases.iter().zip(RENDERED) {
            assert_eq!(name, expected_name);
            assert_eq!(written, expected, "{name}");
        }
    }

    #[test]
    fn a_type_error_before_a_syntax_error_is_reported_as_before() {
        let content = "---\nproject: p\ntitle: T\nstatus: bogus\npriority: high\n\
                       created: 2026-03-14\nbroken: [unclosed\n---\n\nBody.\n";
        let Err(Error::FrontmatterParse(err)) = Document::<Task>::parse(content) else {
            panic!("expected a FrontmatterParse error");
        };
        assert_eq!(
            err.problem(),
            "unknown variant `bogus`, expected one of open, in-progress, needs-review, \
             reviewed, done, blocked, wont-fix"
        );
        assert_eq!((err.line(), err.column()), (Some(4), Some(9)));
        assert_eq!(err.document(), None);
    }

    // -- every typed model is a view over a generic document --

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
    fn every_kind_converts_to_a_doc_and_back_without_loss() {
        let FullFixtures {
            project,
            roadmap,
            phase,
            task,
            plan,
            review,
            run,
        } = full_fixtures();
        assert_converts_without_loss(project, "project");
        assert_converts_without_loss(roadmap, "roadmap");
        assert_converts_without_loss(phase, "phase");
        assert_converts_without_loss(task, "task");
        assert_converts_without_loss(plan, "plan");
        assert_converts_without_loss(review, "review");
        assert_converts_without_loss(run, "run");
    }

    /// `content` read as a `T` from a [`Doc`] writes the same document, and
    /// reading it that way gives what [`Document::parse`] gives.
    fn assert_viewed_through_a_doc<T>(content: &str, what: &str)
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
    {
        let read = Doc::parse(content).unwrap_or_else(|err| panic!("{what}: {err}"));
        let viewed =
            Document::<T>::from_doc(read.clone()).unwrap_or_else(|err| panic!("{what}: {err}"));
        assert_eq!(
            viewed,
            Document::<T>::parse(content).unwrap(),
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

    /// [`assert_viewed_through_a_doc`] for `content`, a document of `kind`.
    fn assert_viewed_through_a_doc_as(kind: &str, content: &str, what: &str) {
        use crate::model::{Project, Roadmap, Run};
        match kind {
            "project" => assert_viewed_through_a_doc::<Project>(content, what),
            "roadmap" => assert_viewed_through_a_doc::<Roadmap>(content, what),
            "phase" => assert_viewed_through_a_doc::<Phase>(content, what),
            "task" => assert_viewed_through_a_doc::<Task>(content, what),
            "plan" => assert_viewed_through_a_doc::<Plan>(content, what),
            "review" => assert_viewed_through_a_doc::<Review>(content, what),
            "run" => assert_viewed_through_a_doc::<Run>(content, what),
            other => panic!("no such kind {other}"),
        }
    }

    /// `content`, a canonical document, with
    /// [`unknown_keys_support::BLOCK`] after its keys, as rdm writes it: a
    /// block scalar that ended the frontmatter no longer does, so the empty
    /// line after it goes.
    fn with_unknown_keys_as_written(content: &str) -> String {
        let close = content[3..].find("\n---\n").unwrap() + 4;
        let head = &content[..close];
        let head = head
            .strip_suffix('\n')
            .filter(|head| head.ends_with('\n'))
            .unwrap_or(head);
        format!("{head}{}{}", unknown_keys_support::BLOCK, &content[close..])
    }

    #[test]
    fn every_kind_read_from_a_doc_writes_the_same_doc() {
        for (kind, content) in CANONICAL {
            let with_keys = with_unknown_keys_as_written(content);
            let read = Doc::parse(&with_keys).unwrap();
            assert!(read.entry("other_tool").is_some(), "{kind}");
            assert!(read.entry("meta").is_some(), "{kind}");
            assert_viewed_through_a_doc_as(kind, &with_keys, &format!("{kind} with unknown keys"));
        }
    }

    #[test]
    fn parse_is_from_doc_of_doc_parse() {
        for (kind, content) in CANONICAL {
            assert_viewed_through_a_doc_as(kind, content, kind);
        }
        // A block scalar running into the closing delimiter is read one
        // line break short both ways.
        let task = CANONICAL
            .iter()
            .find(|(kind, _)| *kind == "task")
            .unwrap()
            .1;
        for block in ["close_reason: |\n  done\n", "note: |\n  two\n  lines\n"] {
            let content = with_block(task, block);
            assert_eq!(
                Document::<Task>::from_doc(Doc::parse(&content).unwrap()).unwrap(),
                Document::<Task>::parse(&content).unwrap(),
                "{block:?}"
            );
        }
    }

    #[test]
    fn from_doc_reports_a_type_error_with_its_line() {
        let content = "---\nproject: p\ntitle: T\nstatus: bogus\npriority: high\n\
                       created: 2026-03-14\n---\n\nBody.\n";
        let Err(Error::FrontmatterParse(parsed)) = Document::<Task>::parse(content) else {
            panic!("expected a FrontmatterParse error from parse");
        };
        let Err(Error::FrontmatterParse(viewed)) =
            Document::<Task>::from_doc(Doc::parse(content).unwrap())
        else {
            panic!("expected a FrontmatterParse error from from_doc");
        };
        assert_eq!(viewed.problem(), parsed.problem());
        assert_eq!(viewed.line(), parsed.line());
        assert_eq!(viewed.column(), parsed.column());
    }

    #[test]
    fn a_doc_viewed_as_another_kind_keeps_what_that_kind_does_not_declare() {
        let content = "---\nphase: 1\nproject: p\ntitle: T\nstatus: in-progress\n\
                       priority: high\ncreated: 2026-03-14\nother_tool: 1.10\n---\n\nBody.\n";
        let doc = Doc::parse(content).unwrap();
        let task = Document::<Task>::from_doc(doc.clone()).unwrap();
        let phase = Document::<Phase>::from_doc(doc).unwrap();
        assert_eq!(phase.frontmatter.phase, 1);
        assert_eq!(phase.frontmatter.status, PhaseStatus::InProgress);

        // The task-only keys, and the one neither kind declares, are kept
        // as they were read.
        let written = phase.to_doc().unwrap();
        let unknown: std::collections::BTreeSet<&str> = written
            .keys()
            .filter(|key| !Phase::declared_keys().contains(key))
            .collect();
        assert_eq!(
            unknown,
            ["created", "other_tool", "priority", "project"].into()
        );
        for (key, text) in [
            ("project", "project: p"),
            ("priority", "priority: high"),
            ("created", "created: 2026-03-14"),
            ("other_tool", "other_tool: 1.10"),
        ] {
            assert_eq!(written.entry(key), Some(text), "{key}");
        }

        // What neither kind declares is what promote_task carries from the
        // task to a phase.
        assert_eq!(
            phase.unknown.undeclared_by(Task::declared_keys()),
            task.unknown.undeclared_by(Phase::declared_keys())
        );
    }

    #[test]
    fn unknown_keys_keep_their_relative_order() {
        let content = "---\nzeta: 1\nproject: p\ntitle: T\nalpha: [b, a]\nstatus: open\n\
                       priority: high\ncreated: 2026-03-14\nmid:\n  k: v\n---\n\nBody.\n";
        let mut doc = Document::<Task>::parse(content).unwrap();
        doc.frontmatter.status = TaskStatus::InProgress;
        assert_eq!(
            doc.render().unwrap(),
            "---\nproject: p\ntitle: T\nstatus: in-progress\npriority: high\n\
             created: 2026-03-14\nzeta: 1\nalpha: [b, a]\nmid:\n  k: v\n---\n\nBody.\n"
        );
    }

    #[test]
    fn unknown_keys_move_after_the_declared_keys_once() {
        let content = "---\nzeta: 1\nproject: p\ntitle: T\nalpha: [b, a]\nstatus: open\n\
                       priority: high\ncreated: 2026-03-14\nmid:\n  k: v\n---\n\nBody.\n";
        let first = Document::<Task>::parse(content).unwrap().render().unwrap();
        assert_ne!(first, content);
        let second = Document::<Task>::parse(&first).unwrap().render().unwrap();
        assert_eq!(second, first);
    }

    #[test]
    fn an_unknown_block_scalar_last_in_the_frontmatter_keeps_its_value() {
        let declared = task_document().render().unwrap();
        for block in [
            "note: |\n  two\n  lines\n",
            "note: |-\n  two\n  lines\n",
            "note: |+\n  two\n  lines\n",
            "note: |\n  two\n  lines\n\n",
            "note: |+\n  two\n  lines\n\n\n",
            "meta:\n  note: >\n    folded\n    text\n",
            // Not last: the declared keys are not either.
            "note: |\n  two\n  lines\nafter: 1\n",
        ] {
            let content = with_block(&declared, block);
            let mut doc = Document::<Task>::parse(&content).unwrap();
            doc.frontmatter.status = TaskStatus::Done;
            let first = doc.render().unwrap();
            let mut expected = frontmatter_value(&content);
            expected["status"] = serde_json::json!("done");
            assert_eq!(frontmatter_value(&first), expected, "{block:?}\n{first}");
            let second = Document::<Task>::parse(&first).unwrap().render().unwrap();
            assert_eq!(second, first, "{block:?}");
        }
    }

    #[test]
    fn an_unknown_block_scalar_before_the_end_keeps_its_value() {
        // Read in the middle of the frontmatter, it ends the text written.
        for header in ["|", "|-", "|+"] {
            let content = format!(
                "---\nnote: {header}\n  two\n  lines\n\nproject: p\ntitle: T\nstatus: open\n\
                 priority: high\ncreated: 2026-03-14\n---\n\nBody.\n"
            );
            let doc = Document::<Task>::parse(&content).unwrap();
            let written = doc.render().unwrap();
            assert_eq!(
                frontmatter_value(&written),
                frontmatter_value(&content),
                "{header}\n{written}"
            );
            let again = Document::<Task>::parse(&written).unwrap().render().unwrap();
            assert_eq!(again, written, "{header}");
        }
    }

    #[test]
    fn an_unknown_key_with_no_value_is_kept() {
        let content = with_block(&task_document().render().unwrap(), "foo:\nbar:   \n");
        let written = Document::<Task>::parse(&content).unwrap().render().unwrap();
        assert_eq!(
            written,
            with_block(&task_document().render().unwrap(), "foo:\nbar:\n")
        );
        assert_eq!(frontmatter_value(&written)["foo"], serde_json::Value::Null);
    }

    #[test]
    fn an_unknown_value_rdm_quotes_to_read_is_kept_bare() {
        let block = "hex: 0X1F\nlimit: .inf\nhuge: 1e999\nnan: -.nan\n";
        let content = with_block(&task_document().render().unwrap(), block);
        let written = Document::<Task>::parse(&content).unwrap().render().unwrap();
        assert_eq!(written, content);
    }

    #[test]
    fn a_tagged_or_anchored_unknown_value_is_kept() {
        let block = "tagged: !!str 1.10\n!!str key: v\na: &x [p, q]\nb: *x\n&k c: *k\n";
        let content = with_block(&task_document().render().unwrap(), block);
        let doc = Document::<Task>::parse(&content).unwrap();
        let written = doc.render().unwrap();
        assert_eq!(written, content);
        let value = frontmatter_value(&written);
        assert_eq!(value["tagged"], serde_json::json!("1.10"));
        assert_eq!(value["b"], serde_json::json!(["p", "q"]));
        assert_eq!(value["c"], serde_json::json!("c"));
    }

    #[test]
    fn a_repeated_unknown_key_and_a_merge_key_are_each_kept() {
        let block = "dup: 1\n<<: {x: 1}\ndup: 2\n";
        let content = with_block(&task_document().render().unwrap(), block);
        let written = Document::<Task>::parse(&content).unwrap().render().unwrap();
        assert_eq!(written, content);
    }

    #[test]
    fn a_crlf_document_keeps_its_unknown_keys() {
        let content = "---\r\nproject: p\r\nver: 1.10\r\ntitle: T\r\nstatus: open\r\n\
                       meta:\r\n  owner: x\r\n  note: |\r\n    two\r\n    lines\r\n\
                       priority: high\r\ncreated: 2026-03-14\r\nlast: |\r\n  end\r\n---\r\n\r\nBody.\r\n";
        let doc = Document::<Task>::parse(content).unwrap();
        let written = doc.render().unwrap();
        assert!(
            !written[..written.find("\n---\n").unwrap()].contains('\r'),
            "{written:?}"
        );
        assert_eq!(
            frontmatter_value(&written),
            frontmatter_value(content),
            "{written}"
        );
        assert_eq!(
            Document::<Task>::parse(&written).unwrap().render().unwrap(),
            written
        );
    }

    #[test]
    fn an_unknown_value_aliasing_a_declared_anchor_is_refused_on_write() {
        let content = "---\nproject: p\ntitle: &t T\nstatus: open\npriority: high\n\
                       created: 2026-03-14\ncopy: *t\n---\n\nBody.\n";
        let doc = Document::<Task>::parse(content).unwrap();
        assert_eq!(doc.frontmatter.title, "T");
        let Err(Error::FrontmatterParse(err)) = doc.render() else {
            panic!("expected a FrontmatterParse error");
        };
        assert!(err.problem().contains("`copy`"), "{err}");
        assert!(err.problem().contains("`*t`"), "{err}");
    }

    #[test]
    fn an_unknown_mapping_in_an_indented_frontmatter_is_kept() {
        let content = "---\n  project: p\n  title: T\n  meta:\n    owner: x\n    ids: [1.10]\n\
                       \x20 status: open\n  priority: high\n  created: 2026-03-14\n  tail: 0123\n\
                       ---\n\nBody.\n";
        let doc = Document::<Task>::parse(content).unwrap();
        let written = doc.render().unwrap();
        assert_eq!(
            written,
            "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             meta:\n  owner: x\n  ids: [1.10]\ntail: 0123\n---\n\nBody.\n"
        );
        assert_eq!(frontmatter_value(&written), frontmatter_value(content));
    }

    #[test]
    fn an_unknown_block_scalar_in_an_indented_frontmatter_keeps_its_value() {
        // Each entry as written at the frontmatter's indentation of two.
        let entries = [
            "  note: |+\n    a\n    b\n",
            "  note: |+\n    a\n    b\n\n",
            "  note: |+\n    a\n  \n",
            "  note: |1\n     x\n",
            "  note: |+1\n     x\n\n",
            "  note: |\n    a\n    b\n",
            "  note: |-\n    a\n    b\n",
            "  note: >\n    a\n    b\n",
            "  meta:\n    note: |+\n      a\n",
        ];
        for entry in entries {
            // In the middle of the frontmatter, and ending it.
            for content in [
                format!(
                    "---\n  project: p\n  title: T\n{entry}  status: open\n  priority: high\n\
                     \x20 created: 2026-03-14\n---\n\nBody.\n"
                ),
                format!(
                    "---\n  project: p\n  title: T\n  status: open\n  priority: high\n\
                     \x20 created: 2026-03-14\n{entry}---\n\nBody.\n"
                ),
            ] {
                let mut doc = Document::<Task>::parse(&content).unwrap();
                doc.frontmatter.status = TaskStatus::InProgress;
                let first = doc.render().unwrap();
                let mut expected = frontmatter_value(&content);
                expected["status"] = serde_json::json!("in-progress");
                assert_eq!(frontmatter_value(&first), expected, "{content}\n{first}");
                let second = Document::<Task>::parse(&first).unwrap().render().unwrap();
                assert_eq!(second, first, "{content}");
            }
        }
    }

    #[test]
    fn an_unknown_block_scalar_in_an_indented_frontmatter_is_its_source_text_outdented() {
        let content = "---\n  project: p\n  title: T\n  note: |+\n    a\n    b\n\n  status: open\n\
                       \x20 priority: high\n  created: 2026-03-14\n---\n\nBody.\n";
        let written = Document::<Task>::parse(content).unwrap().render().unwrap();
        assert_eq!(
            written,
            "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             note: |+\n  a\n  b\n\n\n---\n\nBody.\n"
        );
    }

    #[test]
    fn an_unknown_key_in_a_flow_frontmatter_is_kept() {
        let content = "---\n{project: p, title: T, ver: 1.10, status: open, priority: high,\n\
                       created: 2026-03-14, pair: [x, y]}\n---\n\nBody.\n";
        let written = Document::<Task>::parse(content).unwrap().render().unwrap();
        assert_eq!(
            written,
            "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             ver: 1.10\npair: [x, y]\n---\n\nBody.\n"
        );
    }
}
