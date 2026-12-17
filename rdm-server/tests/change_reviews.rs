//! HTTP- and HTML-level coverage of `change/<sha>` review resolution.
//!
//! The REST surface used to report every change-review comment `unresolved`
//! with `unresolved_reason` and `source_verification_skipped` both absent —
//! indistinguishable from anchors that genuinely no longer resolve — while
//! `rdm review show --format json` reported real states for the same review
//! file. `docs/change-reviews.md` § "The degrade rule" promises the read path
//! degrades *with a note*, so that was a defect against the contract, not a
//! deferral.
//!
//! What this file pins:
//!
//! 1. with a configured local `source.repo`, the REST response's per-comment
//!    resolution objects equal the ones the CLI's own pass produces for the
//!    same review file, and match the states the fixture independently
//!    dictates (one resolved, one drifted);
//! 2. with no source configured, every comment is `unresolved` AND
//!    `source_verification_skipped` is non-null;
//! 3. never `unresolved` with a null note, asserted per comment in BOTH runs;
//! 4. the HTML review section on the page of the item the review's plan
//!    implements renders the same states;
//! 5. every comment carries a `target` link, failing open to its intended file
//!    (marked `unverified`) or the commit when the source cannot answer.
//!
//! Everything is seeded through `rdm-core` against a temp plan repo, and the
//! source repository is a real temp git checkout, exactly as
//! `tests/reviewed_gate.rs` seeds its fixtures.

use std::net::SocketAddr;
use std::path::Path;
use std::process::Command;

use chrono::Utc;
use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{
    Anchor, AnchorState, Plan, PlanStatus, Priority, Review, ReviewComment, ReviewCommentStatus,
    ReviewState, ReviewTarget, Verdict,
};
use rdm_store_fs::FsStore;
use reqwest::Client;
use serde_json::Value;
use tempfile::TempDir;

const PROJECT: &str = "demo";
const ROADMAP: &str = "auth";
const STEM: &str = "phase-1-design";
const REVIEW_ID: &str = "2026-09-19-0900-abcd";
const PLAN: &str = "design-plan";
/// A second change review, holding only anchorless comments — seeded apart
/// from [`REVIEW_ID`] so the other tests' comment counts are untouched.
const DEGRADED_REVIEW_ID: &str = "2026-09-19-0902-d00d";

/// The quote that still resolves at the branch tip, and the one edited away
/// after the review was recorded. Two lines apart on purpose: a quote whose own
/// neighbouring line changed drifts too, which would make the resolved
/// expectation measure the wrong thing.
const RESOLVING_QUOTE: &str = "fn two_renamed";
const DRIFTING_QUOTE: &str = "fn four_renamed";

fn flush(store: &mut FsStore) {
    rdm_core::store::Store::commit(store).unwrap();
}

/// A `git` command in `dir`, isolated from the developer's ambient git config
/// and identity — the same construction `rdm-cli/tests/git_test_support.rs`
/// uses, so a hostile `~/.gitconfig` cannot change what these fixtures build.
fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&git(dir, args).stdout)
        .trim()
        .to_string()
}

/// A source repository whose `topic` branch carries the reviewed head AND one
/// later commit, so exactly one of the two anchored quotes survives at the tip
/// drift is measured against.
fn seed_source_repo() -> (TempDir, String, String) {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\n",
    )
    .unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    let base = git_out(p, &["rev-parse", "HEAD"]);

    git(p, &["checkout", "-b", "topic"]);
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one() {}\nfn two_renamed() {}\nfn three() {}\nfn four_renamed() {}\n",
    )
    .unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "the reviewed change"]);
    let head = git_out(p, &["rev-parse", "HEAD"]);

    // A later commit on the same branch edits the second quote away. The first
    // quote and both of its neighbouring lines are untouched.
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one() {}\nfn two_renamed() {}\nfn three() {}\nfn four_final() {}\n",
    )
    .unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "later work"]);

    (dir, base, head)
}

/// A git repository that is emphatically *not* the project's configured
/// source: its own `main`, its own single commit, no relation to
/// `seed_source_repo`'s history at all. Mirrors `cli_review_change.rs`'s
/// `init_unrelated_repo`.
///
/// Only used by `#[cfg(feature = "git")]` tests, so it is gated the same way
/// — a no-git build has no caller for it.
#[cfg(feature = "git")]
fn init_unrelated_repo() -> (TempDir, String) {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::write(p.join("README.md"), "not the source repo\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "unrelated"]);
    let head = git_out(p, &["rev-parse", "HEAD"]);
    (dir, head)
}

fn phase_item() -> ItemRef {
    ItemRef::Phase {
        roadmap: ROADMAP.to_string(),
        stem: STEM.to_string(),
    }
}

/// Hand-edits `project.md` to configure (or, with `None`, to clear) the
/// project's `source.repo`. There is no CLI command for it, so fixtures write
/// the file, exactly as `cli_review_change.rs` does.
fn set_project_source(plan: &Path, repo: Option<&str>) {
    let path = plan.join("projects").join(PROJECT).join("project.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let kept: Vec<&str> = content
        .lines()
        .filter(|l| !l.starts_with("source:") && !l.starts_with("  repo:"))
        .collect();
    let stripped = format!("{}\n", kept.join("\n"));
    let Some(repo) = repo else {
        std::fs::write(&path, stripped).unwrap();
        return;
    };
    let rest = stripped.strip_prefix("---\n").expect("frontmatter open");
    let end = rest.find("\n---").expect("frontmatter close");
    let (frontmatter, tail) = rest.split_at(end);
    std::fs::write(
        &path,
        format!("---\n{frontmatter}\nsource:\n  repo: \"{repo}\"{tail}"),
    )
    .unwrap();
}

/// A plan repo carrying a roadmap + phase, an approved plan implementing that
/// phase, and a submitted `change/<head>` review with two anchored comments.
fn seed_plan_repo(base: &str, head: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: PROJECT,
            slug: ROADMAP,
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: PROJECT,
            roadmap: ROADMAP,
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("Phase body.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    // Present so the project is well-formed for the HTML page; nothing here
    // depends on it.
    seed_task(
        &mut store,
        SeedTask {
            project: PROJECT,
            slug: "solo",
            title: "Solo",
            priority: Priority::Medium,
            ..Default::default()
        },
    )
    .unwrap();

    let today = Utc::now().date_naive();
    rdm_core::io::write_plan(
        &mut store,
        PROJECT,
        PLAN,
        &Document {
            frontmatter: Plan {
                project: PROJECT.to_string(),
                plan: PLAN.to_string(),
                title: "Design plan".to_string(),
                implements: phase_item(),
                supersedes: None,
                status: PlanStatus::Approved,
                created: today,
                updated: today,
            },
            body: "Plan body.\n".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();

    let anchor = |quote: &str, line: u32| {
        Some(Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: quote.to_string(),
            occurrence: 1,
            start_line: line,
            end_line: line,
        })
    };
    let comment = |id: u32, quote: &str, line: u32| ReviewComment {
        anchor_state: None,
        intended_path: None,
        document: None,
        id,
        doc: None,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor: anchor(quote, line),
        body: format!("A finding about {quote}."),
        reply: None,
    };
    rdm_core::io::write_review(
        &mut store,
        PROJECT,
        REVIEW_ID,
        &Document {
            frontmatter: Review {
                id: REVIEW_ID.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Change {
                    head: head.to_string(),
                    base: Some(base.to_string()),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: Utc::now(),
                submitted: Some(Utc::now()),
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: PLAN.to_string(),
                }),
                change_branch: Some("topic".to_string()),
                follows: None,
                comments: vec![
                    comment(1, RESOLVING_QUOTE, 2),
                    comment(2, DRIFTING_QUOTE, 4),
                ],
            },
            body: "Two findings.\n".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
    flush(&mut store);
    dir
}

/// Writes [`DEGRADED_REVIEW_ID`]: a submitted `change/<head>` review whose
/// three comments are anchorless — an `outside-hunk` one about `src/lib.rs`,
/// a `path-missing` one with no path, and a whole-document one — added through
/// core's own `add_comment`.
fn seed_degraded_review(plan: &Path, head: &str) {
    let mut store = FsStore::new(plan);
    rdm_core::io::write_review(
        &mut store,
        PROJECT,
        DEGRADED_REVIEW_ID,
        &Document {
            frontmatter: Review {
                id: DEGRADED_REVIEW_ID.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Change {
                    head: head.to_string(),
                    base: None,
                },
                state: ReviewState::Draft,
                verdict: None,
                created: Utc::now(),
                submitted: None,
                created_commit: None,
                implements: None,
                change_branch: Some("topic".to_string()),
                follows: None,
                comments: Vec::new(),
            },
            body: "Degraded findings.\n".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
    let comments = [
        (Some(AnchorState::OutsideHunk), Some("src/lib.rs")),
        (Some(AnchorState::PathMissing), None),
        (None, None),
    ];
    for (anchor_state, intended_path) in comments {
        rdm_ext_reviews::ops::add_comment(
            &mut rdm_server::host::hosted(&mut store, &mut rdm_server::host::host()),
            rdm_ext_reviews::ops::AddComment {
                project: PROJECT,
                review_id: DEGRADED_REVIEW_ID,
                body: "An anchorless finding.",
                anchor_state,
                intended_path,
                ..Default::default()
            },
        )
        .unwrap();
    }
    rdm_ext_reviews::ops::submit_review(
        &mut rdm_server::host::hosted(&mut store, &mut rdm_server::host::reviewing_host()),
        PROJECT,
        DEGRADED_REVIEW_ID,
        Some(Verdict::Comment),
    )
    .unwrap();
    flush(&mut store);
}

/// The HAL review resource for [`DEGRADED_REVIEW_ID`].
async fn get_degraded_review_hal(addr: SocketAddr, client: &Client) -> Value {
    let res = client
        .get(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{DEGRADED_REVIEW_ID}"
        ))
        .header("Accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    res.json().await.unwrap()
}

/// The fail-open targets [`DEGRADED_REVIEW_ID`]'s comments carry when the
/// source cannot answer: the intended file, unverified; otherwise the commit.
fn assert_degraded_targets_fail_open(served: &Value, head: &str) {
    assert!(
        served["source_verification_skipped"].is_string(),
        "the skip must be reported: {served}"
    );
    let comments = served["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 3, "{served}");
    let file = &comments[0]["target"];
    assert_eq!(file["level"], "file", "{file}");
    assert_eq!(file["unverified"], true, "{file}");
    assert_eq!(file["link"], format!("rdm:src/src/lib.rs@{head}"));
    assert_eq!(file["reason"], "outside-hunk");
    let missing = &comments[1]["target"];
    assert_eq!(missing["level"], "commit", "{missing}");
    assert_eq!(missing["link"], format!("rdm:src@{head}"));
    assert_eq!(missing["reason"], "path-missing");
    let whole = &comments[2]["target"];
    assert_eq!(whole["level"], "commit", "{whole}");
    assert_eq!(whole["reason"], "whole-document");
}

async fn spawn(dir: &Path) -> (SocketAddr, Client) {
    let state = rdm_server::state::AppState {
        plan_root: dir.to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, Client::new())
}

async fn get_review_json(addr: SocketAddr, client: &Client) -> Value {
    let res = client
        .get(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{REVIEW_ID}"
        ))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    res.json().await.unwrap()
}

/// The invariant that failing used to be indistinguishable from working: a
/// comment may be `unresolved`, but never without SOME explanation — either its
/// own `unresolved_reason` or the review-wide `source_verification_skipped`.
fn assert_never_unresolved_without_a_note(review: &Value) {
    let source_note = review["source_verification_skipped"].as_str();
    for comment in review["comments"].as_array().unwrap() {
        if comment["resolution"]["state"] != "unresolved" {
            continue;
        }
        assert!(
            source_note.is_some() || comment["unresolved_reason"].as_str().is_some(),
            "an unresolved comment with no explanation is exactly the defect: {comment}"
        );
    }
}

/// AC6, case (a). With a configured local source, the REST response reports the
/// states the fixture dictates — and the very same resolution objects the CLI's
/// pass produces for this review file, because both now go through
/// `rdm_ext_reviews::change::resolve_change_review`.
#[cfg(feature = "git")]
#[tokio::test]
async fn rest_change_review_matches_cli_resolution_when_a_source_resolves() {
    let (src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), Some(&src.path().to_string_lossy()));

    let (addr, client) = spawn(plan.path()).await;
    let served = get_review_json(addr, &client).await;

    // The fixture's own, independent expectation: the first quote survives at
    // the branch tip, the second was edited away.
    assert!(
        served["source_verification_skipped"].is_null(),
        "verification really ran, so nothing was skipped: {served}"
    );
    let comments = served["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0]["resolution"]["state"], "resolved");
    assert_eq!(comments[0]["resolution"]["quote"], RESOLVING_QUOTE);
    assert_eq!(comments[1]["resolution"]["state"], "drifted");
    for comment in comments {
        assert!(
            comment["unresolved_reason"].is_null(),
            "a resolvable blob anchor has nothing more specific to say: {comment}"
        );
    }
    assert_never_unresolved_without_a_note(&served);

    // …and field-for-field against the CLI's own pass over the same file. This
    // is what would fail if the server stopped routing through core, or routed
    // through it with the wrong notes slice.
    let store = FsStore::new(plan.path());
    let doc = rdm_ext_reviews::ops::get_review(&store, PROJECT, REVIEW_ID).unwrap();
    let source = rdm_git::GitSourceRepo::new(src.path());
    let reading = rdm_ext_reviews::ops::resolve_review(
        rdm_core::builtin_kinds::builtin(),
        &store,
        PROJECT,
        &doc.frontmatter,
        Some(&source),
    );
    let expected = serde_json::to_value(
        rdm_ext_reviews::json::review_to_json(
            REVIEW_ID,
            &doc,
            &reading.resolutions,
            &reading.comment_notes,
            &reading.targets,
        )
        .with_source_note(reading.source_note),
    )
    .unwrap();
    for (i, comment) in comments.iter().enumerate() {
        assert_eq!(
            comment["target"], expected["comments"][i]["target"],
            "comment {i}'s target must match the CLI's pass"
        );
        assert_eq!(
            comment["resolution"], expected["comments"][i]["resolution"],
            "comment {i}'s resolution must match the CLI's pass"
        );
        assert_eq!(
            comment["unresolved_reason"], expected["comments"][i]["unresolved_reason"],
            "comment {i}'s reason must match the CLI's pass"
        );
    }
    assert_eq!(
        served["source_verification_skipped"], expected["source_verification_skipped"],
        "the source note must match the CLI's pass"
    );
}

/// AC6, case (b). With no `source.repo`, the server cannot resolve anything —
/// and says so. `unresolved` with a null note is the shape this replaces, and it
/// holds in every build, with or without the `git` feature.
#[tokio::test]
async fn rest_change_review_sets_an_explicit_skip_note_without_a_source() {
    let (_src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), None);

    let (addr, client) = spawn(plan.path()).await;
    let served = get_review_json(addr, &client).await;

    let note = served["source_verification_skipped"]
        .as_str()
        .unwrap_or_else(|| panic!("the skip must be reported: {served}"));
    assert!(
        note.contains("this server does not resolve change-review anchors"),
        "the note must name the surface: {note}"
    );
    for comment in served["comments"].as_array().unwrap() {
        assert_eq!(comment["resolution"]["state"], "unresolved", "{comment}");
    }
    assert_never_unresolved_without_a_note(&served);
}

/// AC3, no source. With no `source.repo`, every comment of a change review
/// still carries a `target`: the intended file marked `unverified`, else the
/// commit. Not git-gated — a build without git reaches the same core path.
#[tokio::test]
async fn hal_review_targets_fail_open_without_a_source() {
    let (_src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    seed_degraded_review(plan.path(), &head);
    set_project_source(plan.path(), None);

    let (addr, client) = spawn(plan.path()).await;
    let served = get_degraded_review_hal(addr, &client).await;
    assert_degraded_targets_fail_open(&served, &head);
}

/// AC3, head missing. The configured source opens but does not contain the
/// reviewed head: the same fail-open targets, and the note names the head.
#[cfg(feature = "git")]
#[tokio::test]
async fn hal_review_targets_fail_open_when_the_head_does_not_resolve() {
    let (_src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    seed_degraded_review(plan.path(), &head);
    let (unrelated, _) = init_unrelated_repo();
    set_project_source(plan.path(), Some(&unrelated.path().to_string_lossy()));

    let (addr, client) = spawn(plan.path()).await;
    let served = get_degraded_review_hal(addr, &client).await;
    assert_degraded_targets_fail_open(&served, &head);
    let note = served["source_verification_skipped"].as_str().unwrap();
    assert!(note.contains(&head), "the note must name the head: {note}");
}

/// A plan-repo review on the same server is unaffected: it still resolves
/// against the plan store and carries no source note, so the dispatch really is
/// a dispatch rather than a change-review takeover.
#[tokio::test]
async fn rest_plan_repo_review_still_resolves_against_the_plan_store() {
    let (_src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    let mut store = FsStore::new(plan.path());
    let id = "2026-09-19-0901-beef";
    rdm_core::io::write_review(
        &mut store,
        PROJECT,
        id,
        &Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Item(ItemRef::Phase {
                    roadmap: ROADMAP.to_string(),
                    stem: STEM.to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Comment),
                created: Utc::now(),
                submitted: Some(Utc::now()),
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::TextQuote {
                        quote: "Phase body.".to_string(),
                        prefix: String::new(),
                        suffix: String::new(),
                    }),
                    body: "On the phase body.".to_string(),
                    reply: None,
                }],
            },
            body: "A plan-repo review.\n".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
    flush(&mut store);

    let (addr, client) = spawn(plan.path()).await;
    let res = client
        .get(format!("http://{addr}/projects/{PROJECT}/reviews/{id}"))
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let served: Value = res.json().await.unwrap();
    assert!(
        served["source_verification_skipped"].is_null(),
        "a plan-repo review has no source to skip: {served}"
    );
    assert_eq!(served["comments"][0]["resolution"]["state"], "resolved");
}

/// AC6's HTML clause. A change review reaches the page of the item its
/// `implements` plan implements, and the badges there are computed from the same
/// pass the JSON reports: the resolved comment carries no `outdated` badge, the
/// drifted one does.
#[cfg(feature = "git")]
#[tokio::test]
async fn html_change_review_renders_the_same_states() {
    let (src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), Some(&src.path().to_string_lossy()));

    let (addr, client) = spawn(plan.path()).await;
    let served = get_review_json(addr, &client).await;
    let comments = served["comments"].as_array().unwrap();
    assert_eq!(comments[0]["resolution"]["state"], "resolved");
    assert_eq!(comments[1]["resolution"]["state"], "drifted");

    let res = client
        .get(format!(
            "http://{addr}/projects/{PROJECT}/roadmaps/{ROADMAP}/phases/{STEM}"
        ))
        .header("Accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let html = res.text().await.unwrap();

    assert!(
        html.contains(&format!("review-{REVIEW_ID}")),
        "the change review must reach the page of the item its plan implements"
    );
    // Both comments render; only the drifted one is badged outdated. Anything
    // else — two badges, or none — means the page resolved against the wrong
    // repository, which is what an unconditional plan-store pass did.
    assert!(html.contains(&format!("comment-{REVIEW_ID}-c1")), "{html}");
    assert!(html.contains(&format!("comment-{REVIEW_ID}-c2")), "{html}");
    assert_eq!(
        html.matches("badge-outdated").count(),
        1,
        "exactly one of the two comments is drifted, so exactly one badge: {html}"
    );
    // The resolved comment's quote renders from the SOURCE repository's content,
    // which is only reachable through the change-review pass.
    assert!(
        html.contains(RESOLVING_QUOTE),
        "the resolved anchor's quote must render: {html}"
    );
}

// --- `applied_commit` on a `change/<sha>` review resolves against the
// configured SOURCE repo, not the plan repo — code review 2026-09-23-1828-5aca
// finding `server-change-target-applied-commit-untested` ---

/// A short prefix of the source repo's real HEAD resolves and is stored as
/// the full SHA — proving the server checks the SOURCE repo, not
/// `state.plan_root` (which is an `FsStore` directory with no git repo at
/// all in this fixture, so resolving against it would fail outright).
#[cfg(feature = "git")]
#[tokio::test]
async fn applied_commit_change_review_resolves_short_sha_against_source_repo() {
    let (src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), Some(&src.path().to_string_lossy()));

    let (addr, client) = spawn(plan.path()).await;
    let res = client
        .patch(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{REVIEW_ID}/comments/1"
        ))
        .json(&serde_json::json!({ "applied_commit": &head[..8] }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["comments"][0]["applied_commit"], head.as_str());
}

/// A real commit SHA that exists only in an unrelated repo — never in the
/// configured source, and never in the plan repo either — is refused with a
/// 400 naming the source repo path.
#[cfg(feature = "git")]
#[tokio::test]
async fn applied_commit_change_review_refuses_a_sha_only_in_an_unrelated_repo() {
    let (src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), Some(&src.path().to_string_lossy()));
    let (_unrelated, unrelated_head) = init_unrelated_repo();

    let (addr, client) = spawn(plan.path()).await;
    let res = client
        .patch(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{REVIEW_ID}/comments/1"
        ))
        .json(&serde_json::json!({ "applied_commit": &unrelated_head }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 400);
    let body: Value = res.json().await.unwrap();
    let detail = body["detail"].as_str().unwrap();
    assert!(
        detail.contains("does not resolve to a commit"),
        "must refuse the unresolvable sha: {detail}"
    );
    let src_path = src.path().to_string_lossy().to_string();
    let src_path_canonical = src
        .path()
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    assert!(
        detail.contains(&src_path) || detail.contains(&src_path_canonical),
        "must name the source repo checked, not the plan repo: {detail}"
    );
}

/// With no `source.repo` configured, `applied_commit` on a `change/<sha>`
/// review is refused with a 400 carrying `source_for`'s own detail — never a
/// silent accept, and never the read path's degrade-with-a-note.
#[tokio::test]
async fn applied_commit_change_review_refuses_with_no_source_configured() {
    let (_src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), None);

    let (addr, client) = spawn(plan.path()).await;
    let res = client
        .patch(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{REVIEW_ID}/comments/1"
        ))
        .json(&serde_json::json!({ "applied_commit": &head }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 400);
    let body: Value = res.json().await.unwrap();
    let detail = body["detail"].as_str().unwrap();
    assert!(
        detail.contains("configures no local source repo") || detail.contains("git support"),
        "must carry source_for's own detail: {detail}"
    );
}

/// Makes the plan directory a git checkout with one commit holding everything
/// seeded so far, and returns that commit's SHA.
#[cfg(feature = "git")]
fn commit_plan_repo(plan: &Path) -> String {
    git(plan, &["init", "-b", "main"]);
    git(plan, &["add", "."]);
    git(plan, &["commit", "-m", "seed plan data"]);
    git_out(plan, &["rev-parse", "HEAD"])
}

/// A plan-repo SHA on a `change/` review is the non-default repository for
/// that kind: the response must report `plan` — the value the handler
/// resolved, not the `source` a comment without a recorded repository reads
/// as — and carry no source link.
#[cfg(feature = "git")]
#[tokio::test]
async fn applied_commit_change_review_records_the_plan_repo_for_a_plan_sha() {
    let (src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), Some(&src.path().to_string_lossy()));
    let plan_sha = commit_plan_repo(plan.path());

    let (addr, client) = spawn(plan.path()).await;
    let res = client
        .patch(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{REVIEW_ID}/comments/1"
        ))
        .json(&serde_json::json!({ "applied_commit": &plan_sha }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let body: Value = res.json().await.unwrap();
    let comment = &body["comments"][0];
    assert_eq!(comment["applied_commit"], plan_sha.as_str());
    assert_eq!(comment["applied_commit_repo"], "plan", "{comment}");
    assert!(comment.get("applied_commit_link").is_none(), "{comment}");

    // The stored record says the same on a fresh read.
    let read = get_review_json(addr, &client).await;
    assert_eq!(read["comments"][0]["applied_commit_repo"], "plan");
}

/// A source SHA on a plan-document review is the non-default repository for
/// that kind: the response must report `source` — not the `plan` a comment
/// without a recorded repository reads as — and link the commit.
#[cfg(feature = "git")]
#[tokio::test]
async fn applied_commit_document_review_records_the_source_repo_for_a_source_sha() {
    const DOC_REVIEW_ID: &str = "2026-09-19-0904-d0c5";
    let (src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    set_project_source(plan.path(), Some(&src.path().to_string_lossy()));
    {
        let mut store = FsStore::new(plan.path());
        rdm_core::io::write_review(
            &mut store,
            PROJECT,
            DOC_REVIEW_ID,
            &Document {
                frontmatter: Review {
                    id: DOC_REVIEW_ID.to_string(),
                    author: "reviewer".to_string(),
                    target: ReviewTarget::Item(ItemRef::Task {
                        slug: "solo".to_string(),
                    }),
                    state: ReviewState::Submitted,
                    verdict: Some(Verdict::RequestChanges),
                    created: Utc::now(),
                    submitted: Some(Utc::now()),
                    created_commit: None,
                    implements: None,
                    change_branch: None,
                    follows: None,
                    comments: vec![ReviewComment {
                        anchor_state: None,
                        intended_path: None,
                        document: None,
                        id: 1,
                        doc: None,
                        status: ReviewCommentStatus::Open,
                        applied_commit: None,
                        applied_commit_repo: None,
                        anchor: None,
                        body: "A finding about the task.".to_string(),
                        reply: None,
                    }],
                },
                body: "One finding.\n".to_string(),
                unknown: rdm_core::document::UnknownKeys::default(),
            },
        )
        .unwrap();
        flush(&mut store);
    }
    commit_plan_repo(plan.path());

    let (addr, client) = spawn(plan.path()).await;
    let res = client
        .patch(format!(
            "http://{addr}/projects/{PROJECT}/reviews/{DOC_REVIEW_ID}/comments/1"
        ))
        .json(&serde_json::json!({ "applied_commit": &head }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let body: Value = res.json().await.unwrap();
    let comment = &body["comments"][0];
    assert_eq!(comment["applied_commit"], head.as_str());
    assert_eq!(comment["applied_commit_repo"], "source", "{comment}");
    assert_eq!(
        comment["applied_commit_link"],
        format!("rdm:src@{head}").as_str(),
        "{comment}"
    );
}

// ---------------------------------------------------------------------------
// Follow-up reviews: the review detail reports `follows` and links to it
// ---------------------------------------------------------------------------

const FOLLOW_UP_REVIEW_ID: &str = "2026-09-19-0930-f00d";

/// Writes [`FOLLOW_UP_REVIEW_ID`]: a draft follow-up of [`REVIEW_ID`] whose
/// base is that review's head.
fn seed_follow_up_review(plan: &Path, followed_head: &str) {
    let mut store = FsStore::new(plan);
    rdm_core::io::write_review(
        &mut store,
        PROJECT,
        FOLLOW_UP_REVIEW_ID,
        &Document {
            frontmatter: Review {
                id: FOLLOW_UP_REVIEW_ID.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Change {
                    head: "f".repeat(40),
                    base: Some(followed_head.to_string()),
                },
                state: ReviewState::Draft,
                verdict: None,
                created: Utc::now(),
                submitted: None,
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: PLAN.to_string(),
                }),
                change_branch: Some("topic".to_string()),
                follows: Some(REVIEW_ID.to_string()),
                comments: Vec::new(),
            },
            body: "The triage delta.\n".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        },
    )
    .unwrap();
    flush(&mut store);
}

async fn get_review_hal(addr: SocketAddr, client: &Client, id: &str) -> Value {
    let res = client
        .get(format!("http://{addr}/projects/{PROJECT}/reviews/{id}"))
        .header("Accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    res.json().await.unwrap()
}

#[tokio::test]
async fn a_follow_up_review_detail_carries_follows_and_a_link_to_the_followed_review() {
    let (_src, base, head) = seed_source_repo();
    let plan = seed_plan_repo(&base, &head);
    seed_follow_up_review(plan.path(), &head);
    set_project_source(plan.path(), None);
    let (addr, client) = spawn(plan.path()).await;

    let follow_up = get_review_hal(addr, &client, FOLLOW_UP_REVIEW_ID).await;
    assert_eq!(follow_up["follows"], REVIEW_ID, "{follow_up}");
    assert_eq!(follow_up["target"]["base"], head.as_str(), "{follow_up}");
    assert_eq!(
        follow_up["_links"]["follows"]["href"],
        format!("/projects/{PROJECT}/reviews/{REVIEW_ID}"),
        "{follow_up}"
    );

    // The link resolves to the followed review, which follows nothing and so
    // carries neither the field nor the link.
    let followed = get_review_hal(addr, &client, REVIEW_ID).await;
    assert_eq!(followed["id"], REVIEW_ID);
    assert!(followed.get("follows").is_none(), "{followed}");
    assert!(followed["_links"].get("follows").is_none(), "{followed}");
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
