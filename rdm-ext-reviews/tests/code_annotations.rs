//! The reverse lookup from a code location — `rdm backlinks rdm:src…` —
//! over review comments: [`rdm_ext_reviews::code_annotations`] composes the
//! review comments [`rdm_ext_reviews::comment_annotations`] finds with the
//! document links `rdm_core::ops::links::code_annotations` finds. These
//! cases moved here, with their names, when review logic left `rdm-core`.

use chrono::{TimeZone, Utc};
use rdm_core::builtin_kinds::builtin;
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::kind::DocRef;
use rdm_core::kind_links::{TargetLevel, TargetReason};
use rdm_core::link::Link;
use rdm_core::model::{
    Anchor, AnchorState, Priority, Review, ReviewComment, ReviewCommentStatus, ReviewState,
    ReviewTarget,
};
use rdm_core::ops::links::{BacklinkRef, BacklinkTarget, CodeAnnotation, ReferringDoc};
use rdm_core::source::{MemorySourceRepo, SourceObjectKind, SourceRepo};
use rdm_core::store::MemoryStore;
use rdm_ext_reviews::{Error, Result};

const BASE_SHA: &str = "bbbbbbb2bbbbbbb2bbbbbbb2bbbbbbb2bbbbbbb2";

fn setup() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    store
}

/// [`rdm_ext_reviews::code_annotations`] over the builtin kinds.
fn code_annotations(
    store: &MemoryStore,
    source: &impl SourceRepo,
    project: &str,
    target: &BacklinkTarget,
) -> Result<Vec<CodeAnnotation>> {
    rdm_ext_reviews::code_annotations(builtin(), store, source, project, target)
}

/// The referring document of builtin kind `kind`, or its part `part`.
fn builtin_referring(kind: &str, id: impl Into<String>, part: Option<u32>) -> ReferringDoc {
    ReferringDoc::new(builtin(), &DocRef::new(kind, id), part).unwrap()
}

fn field_ref(field: &'static str) -> BacklinkRef {
    BacklinkRef::Field { field, via: None }
}

fn commit_target(rev: &str) -> BacklinkTarget {
    BacklinkTarget::Commit {
        rev: rev.to_string(),
    }
}

fn review_doc(id: &str, comment: Option<u32>) -> ReferringDoc {
    builtin_referring("review", id.to_string(), comment)
}

fn write_review_with(
    store: &mut MemoryStore,
    id: &str,
    target: ReviewTarget,
    comments: Vec<ReviewComment>,
) {
    let doc = Document {
        frontmatter: Review {
            id: id.to_string(),
            author: "tester".to_string(),
            target,
            state: ReviewState::Submitted,
            verdict: None,
            created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            comments,
        },
        body: "Summary.".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_review(store, "demo", id, &doc).unwrap();
}

const H1: &str = "1111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222";
const REVIEW_H1: &str = "2026-07-02-1000-rvw1";
const LIB: &str = "src/lib.rs";

fn anchored_comment(id: u32, path: &str, start_line: u32, end_line: u32) -> ReviewComment {
    ReviewComment {
        anchor_state: None,
        intended_path: None,
        document: None,
        id,
        doc: None,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor: Some(Anchor::FileQuote {
            path: path.to_string(),
            quote: "fn main() {}".to_string(),
            occurrence: 1,
            start_line,
            end_line,
        }),
        body: "Anchored.".to_string(),
        reply: None,
    }
}

fn anchorless_comment(id: u32, state: AnchorState, intended: Option<&str>) -> ReviewComment {
    ReviewComment {
        anchor_state: Some(state),
        intended_path: intended.map(str::to_string),
        document: None,
        id,
        doc: None,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor: None,
        body: "Anchorless.".to_string(),
        reply: None,
    }
}

/// Two heads each holding `src/lib.rs` (plus `README.md` at `H1`), with
/// `main` → `H1` and `HEAD` at `H1`.
fn code_source() -> MemorySourceRepo {
    MemorySourceRepo::new()
        .with_rev("main", H1)
        .with_rev(H2, H2)
        .with_file(H1, LIB, "fn main() {}\n")
        .with_file(H2, LIB, "fn main() {}\n")
        .with_file(H1, "README.md", "readme\n")
        .with_head(H1)
}

/// A change review at `H1` with a range comment (1), a failed-anchor
/// file comment (2), a whole-document comment (3) and a comment whose
/// intended path is gone (4); a task with a floating
/// `rdm:src/src/lib.rs#L10`; and a phase stamped with `H2` linking the
/// whole file.
fn seed_code_annotations(store: &mut MemoryStore) {
    write_review_with(
        store,
        REVIEW_H1,
        ReviewTarget::Change {
            head: H1.to_string(),
            base: Some(BASE_SHA.to_string()),
        },
        vec![
            anchored_comment(1, LIB, 3, 4),
            anchorless_comment(2, AnchorState::OutsideHunk, Some(LIB)),
            anchorless_comment(3, AnchorState::WholeDocument, None),
            anchorless_comment(4, AnchorState::PathMissing, Some("src/gone.rs")),
        ],
    );
    seed_task(
        store,
        SeedTask {
            project: "demo",
            slug: "floating",
            title: "Floating",
            priority: Priority::Medium,
            tags: None,
            body: Some("See [x](rdm:src/src/lib.rs#L10)."),
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        store,
        rdm_core::ops::CreateRoadmap {
            project: "demo",
            slug: "auth",
            title: "Auth",
            body: None,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        store,
        rdm_core::ops::CreatePhase {
            project: "demo",
            roadmap: "auth",
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("Touches [lib](rdm:src/src/lib.rs)."),
            tags: None,
            difficulty: rdm_core::ops::DifficultyUpdate::Keep,
            model: rdm_core::ops::ModelTierUpdate::Keep,
        },
    )
    .unwrap();
    let mut phase = rdm_core::io::load_phase(store, "demo", "auth", "phase-1-design").unwrap();
    phase.frontmatter.commit = Some(H2.to_string());
    rdm_core::io::write_phase(store, "demo", "auth", "phase-1-design", &phase).unwrap();
}

fn code_target(path: &str, rev: Option<&str>, lines: Option<(u32, Option<u32>)>) -> BacklinkTarget {
    BacklinkTarget::Code {
        path: path.to_string(),
        rev: rev.map(str::to_string),
        lines,
    }
}

fn lib_link(rev: Option<&str>, lines: Option<(u32, Option<u32>)>) -> Link {
    Link::Code {
        path: LIB.to_string(),
        rev: rev.map(str::to_string),
        lines,
    }
}

fn phase_doc() -> ReferringDoc {
    builtin_referring("phase", "auth/phase-1-design", None)
}

fn floating_doc() -> ReferringDoc {
    builtin_referring("task", "floating".to_string(), None)
}

/// `(document, level, link)` of each entry, for compact assertions.
fn summarize(entries: &[CodeAnnotation]) -> Vec<(ReferringDoc, TargetLevel, String)> {
    entries
        .iter()
        .map(|e| (e.document.clone(), e.level, e.link.to_string()))
        .collect()
}

#[test]
fn path_query_returns_range_and_file_comments_and_document_links() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let entries = code_annotations(
        &store,
        &code_source(),
        "demo",
        &code_target(LIB, None, None),
    )
    .unwrap();
    let body = |e: &CodeAnnotation| matches!(e.reference, BacklinkRef::Body { .. });
    assert_eq!(
        entries.iter().map(body).collect::<Vec<_>>(),
        [true, true, false, false]
    );
    assert_eq!(
        entries[0],
        CodeAnnotation {
            document: phase_doc(),
            reference: entries[0].reference.clone(),
            link: lib_link(Some(H2), None),
            level: TargetLevel::File,
            reason: None,
            unverified: false,
        }
    );
    assert_eq!(
        entries[1],
        CodeAnnotation {
            document: floating_doc(),
            reference: entries[1].reference.clone(),
            link: lib_link(None, Some((10, None))),
            level: TargetLevel::Range,
            reason: None,
            unverified: false,
        }
    );
    assert_eq!(
        entries[2..],
        [
            CodeAnnotation {
                document: review_doc(REVIEW_H1, Some(1)),
                reference: BacklinkRef::Anchor,
                link: lib_link(Some(H1), Some((3, Some(4)))),
                level: TargetLevel::Range,
                reason: None,
                unverified: false,
            },
            CodeAnnotation {
                document: review_doc(REVIEW_H1, Some(2)),
                reference: BacklinkRef::Anchor,
                link: lib_link(Some(H1), None),
                level: TargetLevel::File,
                reason: Some(TargetReason::Stored(AnchorState::OutsideHunk)),
                unverified: false,
            },
        ]
    );
}

#[test]
fn commit_query_returns_commit_level_comments_not_path_level_ones() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let entries = code_annotations(&store, &code_source(), "demo", &commit_target(H1)).unwrap();
    assert_eq!(
        entries,
        vec![
            CodeAnnotation {
                document: review_doc(REVIEW_H1, None),
                reference: field_ref("head"),
                link: Link::Commit {
                    rev: H1.to_string()
                },
                level: TargetLevel::Commit,
                reason: None,
                unverified: false,
            },
            CodeAnnotation {
                document: review_doc(REVIEW_H1, Some(3)),
                reference: BacklinkRef::Anchor,
                link: Link::Commit {
                    rev: H1.to_string()
                },
                level: TargetLevel::Commit,
                reason: Some(TargetReason::Stored(AnchorState::WholeDocument)),
                unverified: false,
            },
            CodeAnnotation {
                document: review_doc(REVIEW_H1, Some(4)),
                reference: BacklinkRef::Anchor,
                link: Link::Commit {
                    rev: H1.to_string()
                },
                level: TargetLevel::Commit,
                reason: Some(TargetReason::Stored(AnchorState::PathMissing)),
                unverified: false,
            },
        ]
    );
}

/// A comment about a plan-repo document targets that document, not the
/// reviewed commit, so a commit query does not list it.
#[test]
fn commit_query_does_not_list_a_comment_about_a_plan_document() {
    let mut store = setup();
    let mut about_document = anchorless_comment(1, AnchorState::WholeDocument, None);
    about_document.document = Some(ItemRef::Task {
        slug: "floating".to_string(),
    });
    write_review_with(
        &mut store,
        "2026-07-02-1100-rvw2",
        ReviewTarget::Change {
            head: H2.to_string(),
            base: None,
        },
        vec![
            about_document,
            anchorless_comment(2, AnchorState::WholeDocument, None),
        ],
    );
    let entries = code_annotations(&store, &code_source(), "demo", &commit_target(H2)).unwrap();
    let comments: Vec<Option<u32>> = entries
        .iter()
        .filter(|e| e.document.doc().kind() == "review")
        .map(|e| e.document.part())
        .collect();
    assert_eq!(comments, vec![None, Some(2)], "{entries:?}");
    assert!(
        entries.iter().all(|e| e.level == TargetLevel::Commit),
        "{entries:?}"
    );
}

#[test]
fn commit_query_resolves_its_sha_in_the_source_repository() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    // An abbreviation is expanded exactly by the source repository.
    let source = code_source().with_rev(&H1[..7], H1);
    let entries = code_annotations(&store, &source, "demo", &commit_target(&H1[..7])).unwrap();
    assert_eq!(entries.len(), 3, "{entries:?}");
    // A SHA the checkout lacks is an error, not an empty answer.
    let err = code_annotations(&store, &source, "demo", &commit_target("deadbeef")).unwrap_err();
    assert!(
        matches!(&err, Error::Core(CoreError::SourceRevisionNotFound { rev, .. }) if rev == "deadbeef"),
        "{err:?}"
    );
}

#[test]
fn path_query_never_infers_from_a_diff() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let source = code_source().with_diff(BASE_SHA, H1, LIB, "@@ -1 +1 @@\n-a\n+b\n");
    let entries = code_annotations(&store, &source, "demo", &code_target(LIB, None, None)).unwrap();
    for absent in [3, 4] {
        assert!(
            entries
                .iter()
                .all(|e| e.document != review_doc(REVIEW_H1, Some(absent))),
            "comment {absent} matched a path query: {entries:?}"
        );
    }
}

#[test]
fn revision_narrowing() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let query = |rev: &str| {
        summarize(
            &code_annotations(
                &store,
                &code_source(),
                "demo",
                &code_target(LIB, Some(rev), None),
            )
            .unwrap(),
        )
    };
    let at_h1 = vec![
        (
            review_doc(REVIEW_H1, Some(1)),
            TargetLevel::Range,
            format!("rdm:src/src/lib.rs@{H1}#L3-L4"),
        ),
        (
            review_doc(REVIEW_H1, Some(2)),
            TargetLevel::File,
            format!("rdm:src/src/lib.rs@{H1}"),
        ),
    ];
    assert_eq!(query(H1), at_h1);
    // A branch name resolves through `rev_parse`.
    assert_eq!(query("main"), at_h1);
    assert_eq!(
        query(H2),
        vec![(
            phase_doc(),
            TargetLevel::File,
            format!("rdm:src/src/lib.rs@{H2}")
        )]
    );
    // The floating link is pinned to nothing: absent from every revision
    // query, present without one.
    for rev in [H1, "main", H2] {
        assert!(query(rev).iter().all(|(d, ..)| *d != floating_doc()));
    }
    let all = code_annotations(
        &store,
        &code_source(),
        "demo",
        &code_target(LIB, None, None),
    )
    .unwrap();
    assert!(all.iter().any(|e| e.document == floating_doc()));
}

#[test]
fn line_narrowing() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let docs = |lines| -> Vec<ReferringDoc> {
        code_annotations(
            &store,
            &code_source(),
            "demo",
            &code_target(LIB, None, Some(lines)),
        )
        .unwrap()
        .into_iter()
        .map(|e| e.document)
        .collect()
    };
    // L3-L4 overlaps L4-L8; the file-level comment and whole-file phase
    // link annotate every line.
    assert_eq!(
        docs((4, Some(8))),
        vec![
            phase_doc(),
            review_doc(REVIEW_H1, Some(1)),
            review_doc(REVIEW_H1, Some(2)),
        ]
    );
    // L20 overlaps neither L3-L4 nor the floating L10.
    assert_eq!(
        docs((20, None)),
        vec![phase_doc(), review_doc(REVIEW_H1, Some(2))]
    );
}

#[test]
fn empty_versus_missing_versus_unresolvable() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let source = code_source().with_object_kind(H1, "src", SourceObjectKind::Tree);
    let query = |source: &MemorySourceRepo, target: BacklinkTarget| {
        code_annotations(&store, source, "demo", &target)
    };

    assert_eq!(
        query(&source, code_target("README.md", None, None)).unwrap(),
        vec![]
    );
    let err = query(&source, code_target("src/nope.rs", None, None)).unwrap_err();
    assert!(
        matches!(&err, Error::Core(CoreError::SourcePathNotFound { path, rev }) if path == "src/nope.rs" && rev == H1),
        "{err:?}"
    );
    let err = query(&source, code_target("src", None, None)).unwrap_err();
    assert!(
        matches!(
            &err,
            Error::Core(CoreError::SourcePathNotAFile {
                found: SourceObjectKind::Tree,
                ..
            })
        ),
        "{err:?}"
    );
    assert!(err.to_string().contains("is a directory"), "{err}");
    let err = query(&source, code_target(LIB, Some("deadbeef"), None)).unwrap_err();
    assert!(
        matches!(&err, Error::Core(CoreError::SourceRevisionNotFound { rev, .. }) if rev == "deadbeef"),
        "{err:?}"
    );
    // An unreadable repository propagates, distinct from empty or missing.
    let err = query(
        &source.clone().with_failing_head(),
        code_target("README.md", None, None),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Core(CoreError::Git(_))), "{err:?}");
    // An unborn HEAD is a missing revision.
    let unborn = MemorySourceRepo::new().with_file(H1, "README.md", "readme\n");
    let err = query(&unborn, code_target("README.md", None, None)).unwrap_err();
    assert!(
        matches!(&err, Error::Core(CoreError::SourceRevisionNotFound { rev, .. }) if rev == "HEAD"),
        "{err:?}"
    );
}

#[test]
fn a_path_absent_at_head_but_annotated_earlier_returns_its_entries() {
    let mut store = setup();
    write_review_with(
        &mut store,
        REVIEW_H1,
        ReviewTarget::Change {
            head: H1.to_string(),
            base: Some(BASE_SHA.to_string()),
        },
        vec![anchorless_comment(
            1,
            AnchorState::OutsideHunk,
            Some("src/old.rs"),
        )],
    );
    // `src/old.rs` exists at H1 only; HEAD is H2.
    let source = MemorySourceRepo::new()
        .with_rev(H1, H1)
        .with_rev(H2, H2)
        .with_file(H1, "src/old.rs", "old\n")
        .with_file(H2, LIB, "lib\n")
        .with_head(H2);
    let entries = code_annotations(
        &store,
        &source,
        "demo",
        &code_target("src/old.rs", None, None),
    )
    .unwrap();
    assert_eq!(
        summarize(&entries),
        vec![(
            review_doc(REVIEW_H1, Some(1)),
            TargetLevel::File,
            format!("rdm:src/src/old.rs@{H1}")
        )]
    );
}

#[test]
fn head_missing_is_an_unverified_file_match() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    let source = code_source().with_missing_rev(H1);
    let entries = code_annotations(&store, &source, "demo", &code_target(LIB, None, None)).unwrap();
    let comment_2 = entries
        .iter()
        .find(|e| e.document == review_doc(REVIEW_H1, Some(2)))
        .expect("the intended-path comment is returned");
    assert_eq!(comment_2.level, TargetLevel::File);
    assert!(comment_2.unverified);
}

/// Seeds a task whose body is `[x](<uri>)`.
fn seed_linking_task(store: &mut MemoryStore, slug: &str, uri: &str) {
    let body = format!("See [x]({uri}).");
    seed_task(
        store,
        SeedTask {
            project: "demo",
            slug,
            title: slug,
            priority: Priority::Medium,
            tags: None,
            body: Some(&body),
        },
    )
    .unwrap();
}

fn task_doc(slug: &str) -> ReferringDoc {
    builtin_referring("task", slug.to_string(), None)
}

/// A [`MemorySourceRepo`] whose `rev_parse` rejects option-shaped input
/// with [`Error::InvalidChangeRevisionInput`], the way the real git
/// adapter does before any subprocess.
struct RejectsOptionShaped(MemorySourceRepo);

impl SourceRepo for RejectsOptionShaped {
    fn rev_parse(&self, rev: &str) -> rdm_core::kernel::Result<Option<String>> {
        if rev.starts_with('-') {
            return Err(rdm_core::kernel::Error::InvalidRevisionInput(
                rev.to_string(),
            ));
        }
        self.0.rev_parse(rev)
    }
    fn read_at(
        &self,
        rev: &str,
        path: &str,
    ) -> rdm_core::kernel::Result<rdm_core::source::SourceEntry> {
        if rev.starts_with('-') {
            return Err(rdm_core::kernel::Error::InvalidRevisionInput(
                rev.to_string(),
            ));
        }
        self.0.read_at(rev, path)
    }
    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_core::kernel::Result<Option<String>> {
        self.0.unified_diff(base, head, path)
    }
}

/// The comments a path query at `H1` returns from the shared seed.
fn lib_comments_at_h1() -> Vec<ReferringDoc> {
    vec![
        review_doc(REVIEW_H1, Some(1)),
        review_doc(REVIEW_H1, Some(2)),
    ]
}

#[test]
fn revision_query_omits_a_document_whose_revision_does_not_resolve() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    // `gone-branch` is not in the source: `rev_parse` misses (`Ok(None)`).
    seed_linking_task(&mut store, "gone", "rdm:src/src/lib.rs@gone-branch");
    // A resolvable sibling proves the walk carries on past the miss.
    seed_linking_task(&mut store, "on-main", "rdm:src/src/lib.rs@main");
    let entries = code_annotations(
        &store,
        &code_source(),
        "demo",
        &code_target(LIB, Some(H1), None),
    )
    .unwrap();
    let docs: Vec<ReferringDoc> = entries.into_iter().map(|e| e.document).collect();
    let mut expected = vec![task_doc("on-main")];
    expected.extend(lib_comments_at_h1());
    assert_eq!(docs, expected);
}

#[test]
fn revision_query_omits_a_document_whose_revision_is_option_shaped() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    seed_linking_task(&mut store, "optiony", "rdm:src/src/lib.rs@--all");
    seed_linking_task(&mut store, "on-main", "rdm:src/src/lib.rs@main");
    let entries = code_annotations(
        &store,
        &RejectsOptionShaped(code_source()),
        "demo",
        &code_target(LIB, Some(H1), None),
    )
    .unwrap();
    let docs: Vec<ReferringDoc> = entries.into_iter().map(|e| e.document).collect();
    let mut expected = vec![task_doc("on-main")];
    expected.extend(lib_comments_at_h1());
    assert_eq!(docs, expected);
}

#[test]
fn revision_query_propagates_a_document_revision_git_failure() {
    let mut store = setup();
    seed_code_annotations(&mut store);
    seed_linking_task(&mut store, "broken", "rdm:src/src/lib.rs@broken-branch");
    let source = code_source().with_failing_rev_parse("broken-branch");
    let err =
        code_annotations(&store, &source, "demo", &code_target(LIB, Some(H1), None)).unwrap_err();
    assert!(matches!(&err, Error::Core(CoreError::Git(_))), "{err:?}");
}

/// A task [`seed_task`] writes. `priority` defaults to medium, `tags` to
/// none and `body` to empty.
#[derive(Debug, Clone)]
struct SeedTask<'a> {
    project: &'a str,
    slug: &'a str,
    title: &'a str,
    priority: rdm_core::model::Priority,
    tags: Option<Vec<String>>,
    body: Option<&'a str>,
}

impl Default for SeedTask<'_> {
    fn default() -> Self {
        SeedTask {
            project: "",
            slug: "",
            title: "",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: None,
        }
    }
}

/// Writes `req` as an open task created today, straight through the task
/// kind's typed view: the task operations live in the tasks extension.
fn seed_task(
    store: &mut impl rdm_core::store::Store,
    req: SeedTask<'_>,
) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
    let doc = rdm_core::document::Document {
        frontmatter: rdm_core::model::Task {
            project: req.project.to_string(),
            title: req.title.to_string(),
            status: rdm_core::model::TaskStatus::Open,
            priority: req.priority,
            created: chrono::Local::now().date_naive(),
            tags: rdm_core::tags::normalize_optional_tags(req.tags),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: req.body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(store, req.project, req.slug, &doc)?;
    Ok(doc)
}
