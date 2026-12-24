//! Reading and writing review files: the review kind's typed view over
//! the store, placed and enumerated through [`crate::kind::registry`].

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::io::parse_stored;
use rdm_kernel::store::Store;

use crate::model::Review;
use crate::{Error, Result};

/// Loads and parses a review document from the store.
///
/// Loading validates stored change identity syntax without source access.
/// It does not check target existence: a review whose target
/// roadmap/phase/task has been renamed or deleted (a dangling target) still
/// loads successfully.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review file does not exist,
/// [`CoreError::Io`] on read failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_review(store: &impl Store, project: &str, review_id: &str) -> Result<Document<Review>> {
    let path = crate::kind::review_path(project, review_id);
    if !store.exists(&path) {
        return Err(Error::ReviewNotFound(review_id.to_string()));
    }
    let content = store.read(&path)?;
    let doc: Document<Review> = parse_stored(&path, &content)?;
    doc.frontmatter.target.validate_stored_identity()?;
    Ok(doc)
}

/// Lists all reviews for a project, sorted by review id.
///
/// Returns `(id, Document<Review>)` tuples. Returns an empty vec if the
/// reviews directory doesn't exist. The readers of the review kind's typed
/// view in this crate list with it, and
/// [`filter_reviews`](crate::ops::filter_reviews) filters it; other
/// extensions read reviews through `review.records`.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`CoreError::ProjectNotFound`] if the project does not exist,
/// [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a
/// review file has invalid frontmatter.
pub fn list_reviews(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Review>)>> {
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let mut reviews: Vec<(String, Document<Review>)> = Vec::new();
    for found in crate::kind::registry().enumerate(
        store,
        rdm_core::vocabulary::REVIEW,
        Some(rdm_core::vocabulary::ACTIVE),
        &[("project", project)],
    )? {
        let id = found.at.id().to_string();
        let doc = load_review(store, project, &id)?;
        reviews.push((id, doc));
    }
    reviews.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(reviews)
}

/// Writes a review document to the store.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`CoreError::Io`] if writing fails, or
/// [`CoreError::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_review(
    store: &mut impl Store,
    project: &str,
    review_id: &str,
    doc: &Document<Review>,
) -> Result<()> {
    doc.frontmatter.target.validate_stored_identity()?;
    let path = crate::kind::review_path(project, review_id);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::Project;
    use rdm_kernel::store::{MemoryStore, RelPath};

    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        let project_doc = Document {
            frontmatter: Project {
                name: "test".to_string(),
                title: "Test Project".to_string(),
                source: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        store
            .write(
                &rdm_core::paths::project_md_path("test"),
                project_doc.render().unwrap(),
            )
            .unwrap();
        store
    }

    fn sample_review(id: &str) -> Document<Review> {
        use crate::model::{
            Anchor, Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict,
        };
        use rdm_core::model::ReviewTarget;
        Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Phase {
                    roadmap: "alpha".to_string(),
                    stem: "phase-1-one".to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: "2026-07-01T14:30:00Z".parse().unwrap(),
                submitted: Some("2026-07-01T14:55:00Z".parse().unwrap()),
                created_commit: Some("a1b2c3d".to_string()),
                comments: vec![ReviewComment {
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
                        quote: "quoted".to_string(),
                        prefix: "before ".to_string(),
                        suffix: " after".to_string(),
                    }),
                    body: "Tighten this.".to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
            },
            body: "Review summary.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    #[test]
    fn write_and_load_review_round_trip() {
        let mut store = setup_store();
        let doc = sample_review("2026-07-01-1430-a1b2");
        write_review(&mut store, "test", "2026-07-01-1430-a1b2", &doc).unwrap();
        let loaded = load_review(&store, "test", "2026-07-01-1430-a1b2").unwrap();
        assert_eq!(loaded.frontmatter, doc.frontmatter);
        assert_eq!(loaded.body, "Review summary.\n");
    }

    fn run_time(s: &str) -> rdm_kernel::Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn load_review_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_review(&store, "test", "nonexistent"),
            Err(Error::ReviewNotFound(_))
        ));
    }

    // -- files the previous writer wrote --
    //
    // Each constant is a whole file as `serde_yaml` wrote it: the text was
    // generated once, while that writer was the one in use, and is kept as
    // written. It is never generated again; the writer in use now lays the
    // same documents out differently. `\u{2028}` stands for the raw
    // character, which that writer put in the file unescaped.

    const PREVIOUS_REVIEW: &str = "\
---
id: 2026-11-11-2018-af41
author: ed@example.com
target:
  kind: change
  head: 12345e6789012345678901234567890123456789
  base: abcdef0123456789abcdef0123456789abcdef01
state: submitted
verdict: request-changes
created: 2026-09-24T15:30:12Z
submitted: 2026-09-24T15:31:00Z
created_commit: abc1234
implements: rdm:plan/impl-parser
change_branch: roadmap/alpha
comments:
- id: 1
  doc:
    kind: phase
    stem: phase-3-three
  status: open
  anchor:
    anchor_type: text-quote
    quote: '## Acceptance Criteria'
    prefix: |+
      right?

    suffix: |2-


      - [ ] Criterion
  body: |
    Tighten this.

    It contradicts step 3.
  reply: |-
    Done.
    See the next commit.
- id: 2
  status: addressed
  applied_commit: beefcafe
  anchor:
    anchor_type: line-range
    start_line: 3
    end_line: 9
    snippet: |
      let x = 1;
      let y\u{2028}      = 2;
  anchor_state: relocated
  intended_path: src/lib.rs
  body: A one-line body.
  reply: \"Tab\\there, next-line\\Nthere.\"
- id: 3
  status: open
  anchor:
    anchor_type: file-quote
    path: rdm-core/src/io.rs
    quote: fn main() {}
    occurrence: 2
    start_line: 1
    end_line: 4
  body: Another one.
- id: 4
  status: open
  anchor:
    anchor_type: heading-path
    depth: 3
    extra: {}
    label: a string
    parent: null
    path: []
    pinned: true
    ratio: 1.0
    span:
      from: 2
      note: kept
    weight: 1e300
  body: |
    The last comment.
---

Overall summary.
";

    const PREVIOUS_REVIEW_WITHOUT_COMMENTS: &str = "\
---
id: 2026-07-01-0900-c3d4
author: '@ed'
target:
  kind: task
  slug: fix-login
state: draft
created: 2026-07-01T09:00:00Z
comments: []
---

Draft in progress.
";

    /// What [`PREVIOUS_REVIEW`] is read to. Two readings are inherited and
    /// differ from what was written: the U+2028 in the second comment's
    /// snippet is a line break, and the last comment's body, the last value
    /// of the frontmatter, has lost its final line break.
    fn previous_review() -> Document<Review> {
        use crate::model::{
            Anchor, CommentDoc, CommentDocKind, ReviewComment, ReviewCommentStatus, ReviewState,
            Verdict,
        };
        use rdm_core::model::{AnchorState, ReviewTarget};
        let comment = |id: u32, anchor: Anchor, body: &str| ReviewComment {
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: Some(anchor),
            anchor_state: None,
            intended_path: None,
            document: None,
            gating: false,
            body: body.to_string(),
            reply: None,
        };
        Document {
            frontmatter: Review {
                id: "2026-11-11-2018-af41".to_string(),
                author: "ed@example.com".to_string(),
                target: ReviewTarget::Change {
                    head: "12345e6789012345678901234567890123456789".to_string(),
                    base: Some("abcdef0123456789abcdef0123456789abcdef01".to_string()),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: run_time("2026-09-24T15:30:12Z"),
                submitted: Some(run_time("2026-09-24T15:31:00Z")),
                created_commit: Some("abc1234".to_string()),
                implements: Some(ItemRef::Plan {
                    slug: "impl-parser".to_string(),
                }),
                change_branch: Some("roadmap/alpha".to_string()),
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: vec![
                    ReviewComment {
                        doc: Some(CommentDoc {
                            kind: CommentDocKind::Phase,
                            stem: "phase-3-three".to_string(),
                        }),
                        reply: Some("Done.\nSee the next commit.".to_string()),
                        ..comment(
                            1,
                            Anchor::TextQuote {
                                quote: "## Acceptance Criteria".to_string(),
                                prefix: "right?\n\n".to_string(),
                                suffix: "\n\n- [ ] Criterion".to_string(),
                            },
                            "Tighten this.\n\nIt contradicts step 3.\n",
                        )
                    },
                    ReviewComment {
                        status: ReviewCommentStatus::Addressed,
                        applied_commit: Some("beefcafe".to_string()),
                        anchor_state: Some(AnchorState::Unknown("relocated".to_string())),
                        intended_path: Some("src/lib.rs".to_string()),
                        reply: Some("Tab\there, next-line\u{85}there.".to_string()),
                        ..comment(
                            2,
                            Anchor::LineRange {
                                start_line: 3,
                                end_line: 9,
                                snippet: "let x = 1;\nlet y\n= 2;\n".to_string(),
                            },
                            "A one-line body.",
                        )
                    },
                    comment(
                        3,
                        Anchor::FileQuote {
                            path: "rdm-core/src/io.rs".to_string(),
                            quote: "fn main() {}".to_string(),
                            occurrence: 2,
                            start_line: 1,
                            end_line: 4,
                        },
                        "Another one.",
                    ),
                    comment(
                        4,
                        Anchor::Unknown {
                            anchor_type: "heading-path".to_string(),
                            raw: serde_json::json!({
                                "anchor_type": "heading-path",
                                "depth": 3,
                                "extra": {},
                                "label": "a string",
                                "parent": null,
                                "path": [],
                                "pinned": true,
                                "ratio": 1.0,
                                "span": {"from": 2, "note": "kept"},
                                "weight": 1e300,
                            }),
                        },
                        "The last comment.",
                    ),
                ],
            },
            body: "Overall summary.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// What [`PREVIOUS_REVIEW_WITHOUT_COMMENTS`] holds.
    fn previous_review_without_comments() -> Document<Review> {
        use crate::model::ReviewState;
        use rdm_core::model::ReviewTarget;
        Document {
            frontmatter: Review {
                id: "2026-07-01-0900-c3d4".to_string(),
                author: "@ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: run_time("2026-07-01T09:00:00Z"),
                submitted: None,
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: vec![],
            },
            body: "Draft in progress.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// Stores `file`, a file the previous writer wrote, at `path` and
    /// asserts that it is read to `expected`, that writing what was read
    /// and reading it again gives the same document, and that writing that
    /// a second time leaves the stored bytes as the first write left them.
    /// Each file holds single quotes, so it is not written back as it was:
    /// the first write reformats it, and only the first.
    fn assert_previous_file_keeps_its_document<T>(
        path: &RelPath,
        file: &str,
        expected: &Document<T>,
        load: impl Fn(&MemoryStore) -> Result<Document<T>>,
        write: impl Fn(&mut MemoryStore, &Document<T>) -> Result<()>,
    ) where
        T: PartialEq + std::fmt::Debug,
    {
        let mut store = MemoryStore::new();
        store.write(path, file.to_string()).unwrap();

        let loaded = load(&store).unwrap();
        // An anchor of a type this build does not know keeps its text too.
        let same = |read: &Document<T>, what: &str| {
            assert_eq!(read.frontmatter, expected.frontmatter, "{path}: {what}");
            assert_eq!(read.body, expected.body, "{path}: {what}");
        };
        same(&loaded, "as the previous writer left it");

        write(&mut store, &loaded).unwrap();
        let first = store.read(path).unwrap();
        let reloaded = load(&store).unwrap();
        same(&reloaded, &format!("once rewritten\n{first}"));
        assert_ne!(first, file, "{path}: rewritten as it was");

        write(&mut store, &reloaded).unwrap();
        let second = store.read(path).unwrap();
        assert_eq!(second, first, "{path}: written a second time");
    }

    #[test]
    fn a_review_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        assert_previous_file_keeps_its_document(
            &crate::kind::review_path("rdm", "2026-11-11-2018-af41"),
            PREVIOUS_REVIEW,
            &previous_review(),
            |store| load_review(store, "rdm", "2026-11-11-2018-af41"),
            |store, doc| write_review(store, "rdm", "2026-11-11-2018-af41", doc),
        );
        assert_previous_file_keeps_its_document(
            &crate::kind::review_path("rdm", "2026-07-01-0900-c3d4"),
            PREVIOUS_REVIEW_WITHOUT_COMMENTS,
            &previous_review_without_comments(),
            |store| load_review(store, "rdm", "2026-07-01-0900-c3d4"),
            |store, doc| write_review(store, "rdm", "2026-07-01-0900-c3d4", doc),
        );
    }
}
