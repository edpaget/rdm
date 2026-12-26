//! `review.list` and `review.requests` locate comments only for a caller that
//! uses the whole output.

mod support;

use std::cell::Cell;

use rdm_core::document::Document;
use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::model::{
    Anchor, Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict,
};
use rdm_host::adapter::FORMAT_CONTEXT;
use rdm_host::{CallContext, Ports, RepoPorts, Workspace};
use rdm_kernel::source::{
    ChangeSource, MemorySourceRepo, SourceEntry, SourceHistory, SourceListing, SourceRepo,
};
use rdm_kernel::store::Store;
use serde_json::{Value, json};
use support::{PROJECT, Repo, host};

const HEAD: &str = "1111111111111111111111111111111111111111";

/// A source holding `src/lib.rs` at [`HEAD`] that counts the reads made of
/// it.
struct CountingSource {
    files: MemorySourceRepo,
    reads: Cell<usize>,
}

impl CountingSource {
    fn new() -> CountingSource {
        CountingSource {
            files: MemorySourceRepo::new()
                .with_rev(HEAD, HEAD)
                .with_file(HEAD, "src/lib.rs", "fn main() {}\n")
                .with_head(HEAD),
            reads: Cell::new(0),
        }
    }

    /// The files, one more read counted.
    fn read(&self) -> &MemorySourceRepo {
        self.reads.set(self.reads.get() + 1);
        &self.files
    }
}

impl SourceRepo for CountingSource {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.read().rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.read().read_at(rev, path)
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        self.read().list_at(rev, dir)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.read().unified_diff(base, head, path)
    }

    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        self.read().history_at(rev, days)
    }

    fn location(&self) -> Option<String> {
        self.files.location()
    }
}

impl ChangeSource for CountingSource {
    fn merge_base(&self, _a: &str, _b: &str) -> rdm_kernel::Result<Option<String>> {
        self.read();
        Ok(None)
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        self.read();
        Ok(None)
    }

    fn is_reachable(&self, _commit: &str) -> rdm_kernel::Result<bool> {
        self.read();
        Ok(true)
    }
}

/// A plan repo with one submitted change review requesting changes, whose
/// one comment is anchored in `src/lib.rs`.
fn seed() -> Repo {
    let mut repo = Repo::new();
    let id = "2026-07-02-1000-rvw1";
    let review = Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "ed".to_string(),
            target: ReviewTarget::Change {
                head: HEAD.to_string(),
                base: None,
            },
            state: ReviewState::Submitted,
            verdict: Some(Verdict::RequestChanges),
            created: "2026-07-02T10:00:00Z".parse().unwrap(),
            submitted: None,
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
                anchor: Some(Anchor::FileQuote {
                    path: "src/lib.rs".to_string(),
                    quote: "fn main() {}".to_string(),
                    occurrence: 1,
                    start_line: 1,
                    end_line: 1,
                }),
                anchor_state: None,
                intended_path: None,
                document: None,
                gating: false,
                body: "A finding.".to_string(),
                reply: None,
            }],
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut repo.store, PROJECT, id, &review).unwrap();
    repo.store.commit().unwrap();
    repo
}

/// `op`'s output with `entry` as the call context's [`FORMAT_CONTEXT`], and
/// how many reads of the source it made.
fn call(repo: &mut Repo, op: &str, entry: Option<Value>) -> (Value, usize) {
    let source = CountingSource::new();
    let mut context = CallContext::new(Some("ed".to_string()));
    if let Some(entry) = entry {
        context = context.with_entry(FORMAT_CONTEXT, entry).unwrap();
    }
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&source),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let output = host()
        .call(
            Ports::new(&mut repo.store, &context).with_workspace(workspace),
            op,
            json!({ "project": PROJECT }),
        )
        .unwrap()
        .output;
    (output, source.reads.get())
}

#[test]
fn a_list_printed_without_positions_locates_nothing() {
    let mut repo = seed();
    for op in ["review.requests", "review.list"] {
        for format in ["human", "table", "markdown"] {
            let entry = json!({ "operation": op, "format": format });
            let (output, reads) = call(&mut repo, op, Some(entry));
            assert_eq!(reads, 0, "{op} {format}");
            let review = &output[0];
            assert_eq!(
                review["comments"][0]["resolution"]["state"], "unresolved",
                "{op} {format}: {review}"
            );
            assert!(
                review["source_verification_skipped"]
                    .as_str()
                    .is_some_and(|note| note.contains(format)),
                "the output says why nothing is located: {review}"
            );
        }
    }
}

#[test]
fn a_list_used_whole_locates_every_comment() {
    let mut repo = seed();
    for (op, other) in [
        ("review.requests", "review.list"),
        ("review.list", "acme.nested"),
    ] {
        for entry in [
            None,
            Some(json!({ "operation": op, "format": "json" })),
            Some(json!({ "operation": other, "format": "human" })),
        ] {
            let (output, reads) = call(&mut repo, op, entry.clone());
            assert!(reads > 0, "{op} {entry:?}");
            assert_eq!(
                output[0]["comments"][0]["resolution"]["state"], "resolved",
                "{op} {entry:?}: {output}"
            );
        }
    }
}
