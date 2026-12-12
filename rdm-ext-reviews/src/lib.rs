#![warn(missing_docs)]
//! rdm-ext-reviews: rdm's built-in `reviews` extension.
//!
//! It offers the review commands as host operations, wrapping the same
//! `rdm_core` functions the `rdm review …` commands call: `review.blocked`,
//! `review.list`, `review.requests`, `review.show`, `review.start`,
//! `review.comment`, `review.submit`, `review.update` and `review.delete`.
//! A command that prints JSON has an operation returning that JSON;
//! `review.submit` returns the submitted review, `review.delete` names what
//! it deleted, and `review.comment` returns the comment it added.
//!
//! Documents are read and written through a [`HostStore`]. A `change/`
//! review's anchors are read through the source the caller attached
//! ([`HostChangeSource`]). Starting a `change/` review, following one, deriving a
//! comment's anchor in source, and resolving an applied commit read the
//! caller's repositories, which reach an operation through the workspace
//! ports; until those are attached, such input is refused as
//! `invalid-input` before anything is staged.
//!
//! The review's author is the `author` input, else the call context's
//! actor; `review.list`'s `mine` is the actor too.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-reviews` cargo feature.

use rdm_core::anchor::{LineRange, QuoteSelector};
use rdm_core::item_ref::ItemRef;
use rdm_core::json;
use rdm_core::model::{AnchorState, ReviewCommentStatus, ReviewState, ReviewTarget, Verdict};
use rdm_core::ops::BodyUpdate;
use rdm_core::ops::reviews::{
    AddComment, AnchorRequest, CreateReview, OnAnchorFailure, ReviewFilter, ReviewTransition,
    UpdateComment,
};
use rdm_extkit::Kit;
use rdm_extkit::schema::{
    array_of, boolean, enum_of, integer, object, object_with, project, slug, string,
};
use rdm_host::{
    Extension, ExtensionError, Host, HostChangeSource, HostStore, Manifest, OperationSpec, RepoRole,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The built-in `reviews` extension.
#[derive(Debug, Default)]
pub struct ReviewsExtension;

impl ReviewsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "reviews";

    /// The extension.
    #[must_use]
    pub fn new() -> ReviewsExtension {
        ReviewsExtension
    }
}

const KIT: Kit = Kit::new(ReviewsExtension::NAME);

const STATES: &[&str] = &["draft", "submitted", "addressed", "dismissed"];
const VERDICTS: &[&str] = &["approve", "request-changes", "comment"];

/// The keys every review (`review show --format json`) carries.
fn review_schema() -> Value {
    object_with(&["id", "author", "target", "state", "created", "comments"])
}

#[allow(clippy::too_many_arguments)]
fn op(
    name: &str,
    summary: &str,
    required: &[&str],
    properties: Value,
    output: Value,
    mutates: bool,
    positional: &[&str],
    body: Option<&str>,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input: object(required, properties),
        output,
        mutates,
        hints: rdm_extkit::hints(positional, body),
    }
}

#[allow(clippy::too_many_lines)]
fn operations() -> Vec<OperationSpec> {
    vec![
        op(
            "review.blocked",
            "List the blocked phases, with the reason each is blocked",
            &["project"],
            json!({ "project": project() }),
            array_of(object_with(&["identifier", "project", "title"])),
            false,
            &[],
            None,
        ),
        op(
            "review.list",
            "List reviews, by target, state, verdict, author or open comments",
            &["project"],
            json!({
                "project": project(), "on": slug(), "state": enum_of(STATES),
                "verdict": enum_of(VERDICTS), "author": string(), "mine": boolean(),
                "open_comments": boolean()
            }),
            array_of(review_schema()),
            false,
            &[],
            None,
        ),
        op(
            "review.requests",
            "The submitted reviews requesting changes",
            &["project"],
            json!({ "project": project() }),
            array_of(review_schema()),
            false,
            &[],
            None,
        ),
        op(
            "review.show",
            "Show a review with each comment's anchor resolved",
            &["project", "review_id"],
            json!({ "project": project(), "review_id": slug(), "no_body": boolean() }),
            review_schema(),
            false,
            &["review_id"],
            None,
        ),
        op(
            "review.start",
            "Start a draft review of a roadmap, phase, task or plan",
            &["project", "on"],
            json!({
                "project": project(), "on": slug(), "base": slug(), "implements": slug(),
                "follows": slug(), "author": string(), "body": string()
            }),
            review_schema(),
            true,
            &[],
            Some("body"),
        ),
        op(
            "review.comment",
            "Add a comment to a draft review, anchored or whole-document",
            &["project", "review_id", "body"],
            json!({
                "project": project(), "review_id": slug(), "quote": string(), "path": slug(),
                "occurrence": integer(1), "near_line": integer(1), "line": slug(),
                "doc": slug(), "anchor_state": slug(), "intended_path": slug(),
                "document": slug(),
                "on_anchor_failure": enum_of(&["refuse", "whole-document"]),
                "body": string()
            }),
            object_with(&["review_id", "comment_id", "anchored"]),
            true,
            &["review_id"],
            Some("body"),
        ),
        op(
            "review.submit",
            "Submit a draft review with a verdict",
            &["project", "review_id", "verdict"],
            json!({
                "project": project(), "review_id": slug(), "verdict": enum_of(VERDICTS),
                "body": string()
            }),
            review_schema(),
            true,
            &["review_id"],
            Some("body"),
        ),
        op(
            "review.update",
            "Resolve a review's comment, or close the review",
            &["project", "review_id"],
            json!({
                "project": project(), "review_id": slug(),
                "state": enum_of(&["addressed", "dismissed"]), "comment": integer(1),
                "status": slug(), "applied_commit": slug(), "reply": string()
            }),
            review_schema(),
            true,
            &["review_id"],
            None,
        ),
        op(
            "review.source",
            "The source identity a review of an item binds: checkout, branch, base, head",
            &["project", "on"],
            json!({
                "project": project(), "on": slug(), "source": string(), "base": string(),
                "expected_head": string(), "expected_branch": string(), "no_code": boolean()
            }),
            object_with(&["item", "repository", "path", "branch", "base", "head"]),
            false,
            &[],
            None,
        ),
        op(
            "review.pending",
            "The needs-review items in scope of the invoking checkout",
            &["project"],
            json!({ "project": project() }),
            array_of(object_with(&["kind", "identifier", "project", "title"])),
            false,
            &[],
            None,
        ),
        op(
            "review.restamp",
            "Restamp the in-scope needs-review items with the checkout's HEAD",
            &["project"],
            json!({ "project": project() }),
            array_of(object_with(&["kind", "identifier", "project"])),
            true,
            &[],
            None,
        ),
        op(
            "review.delete",
            "Delete a draft review, or a submitted one with `force`",
            &["project", "review_id"],
            json!({ "project": project(), "review_id": slug(), "force": boolean() }),
            object_with(&["deleted"]),
            true,
            &["review_id"],
            None,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectInput {
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    on: Option<String>,
    state: Option<String>,
    verdict: Option<String>,
    author: Option<String>,
    #[serde(default)]
    mine: bool,
    #[serde(default)]
    open_comments: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowInput {
    project: String,
    review_id: String,
    #[serde(default)]
    no_body: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartInput {
    project: String,
    on: String,
    base: Option<String>,
    implements: Option<String>,
    follows: Option<String>,
    author: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentInput {
    project: String,
    review_id: String,
    quote: Option<String>,
    path: Option<String>,
    occurrence: Option<usize>,
    near_line: Option<u32>,
    line: Option<String>,
    doc: Option<String>,
    anchor_state: Option<String>,
    intended_path: Option<String>,
    document: Option<String>,
    on_anchor_failure: Option<String>,
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitInput {
    project: String,
    review_id: String,
    verdict: String,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateInput {
    project: String,
    review_id: String,
    state: Option<String>,
    comment: Option<u32>,
    status: Option<String>,
    applied_commit: Option<String>,
    reply: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceInput {
    project: String,
    on: String,
    source: Option<String>,
    base: Option<String>,
    expected_head: Option<String>,
    expected_branch: Option<String>,
    #[serde(default)]
    no_code: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteInput {
    project: String,
    review_id: String,
    #[serde(default)]
    force: bool,
}

fn core(err: rdm_core::error::Error) -> ExtensionError {
    KIT.core(err)
}

/// A status-write refusal or core error as this extension reports it.
fn status_error(err: rdm_core::ops::status_write::StatusWriteError) -> ExtensionError {
    match err {
        rdm_core::ops::status_write::StatusWriteError::Core(err) => core(err),
        rdm_core::ops::status_write::StatusWriteError::Refused(message) => {
            KIT.invalid_input(message)
        }
    }
}

/// The workspace's source repository a `change/` review reads, or why there
/// is none (as the caller found it).
fn change_source(host: &dyn Host) -> Result<HostChangeSource<'_>, ExtensionError> {
    match anchor_source(host) {
        Ok(Some(source)) => Ok(source),
        Ok(None) => Err(KIT.invalid_input("no source repository is attached to this call")),
        Err(reason) => Err(KIT.invalid_input(reason)),
    }
}

/// The plan the invoking worktree's item implements: the checkout must be
/// a registered phase or task worktree, whose item has one approved plan.
fn implemented_by_checkout(
    store: &HostStore<'_>,
    project: &str,
) -> Result<ItemRef, ExtensionError> {
    use std::path::{Path, PathBuf};

    let host = store.host_ref();
    let infer = |message: &str| {
        KIT.invalid_input(format!(
            "{message}, so the implemented plan cannot be inferred — pass implements \
             rdm:plan/<slug>"
        ))
    };
    let cwd = host
        .repo_location(RepoRole::Checkout)
        .and_then(Result::ok)
        .filter(|l| l.git_checkout)
        .map(|l| PathBuf::from(l.path))
        .ok_or_else(|| infer("not inside a recognized phase or task worktree"))?;
    let canonical = |path: &Path| {
        host.worktree_canonical_path(RepoRole::Checkout, path)
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let here = canonical(&cwd);
    let worktree = host
        .worktree_list(RepoRole::Checkout)
        .unwrap_or_default()
        .into_iter()
        .find(|w| here.starts_with(canonical(&w.path)))
        .ok_or_else(|| infer("not inside a recognized phase or task worktree"))?;
    let item = match worktree.key.split_once('/') {
        Some(("task", slug)) => ItemRef::Task {
            slug: slug.to_string(),
        },
        Some((roadmap, stem)) => ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: stem.to_string(),
        },
        None => {
            return Err(KIT.invalid_input(format!(
                "this worktree covers the whole roadmap '{}', which has no single plan to infer \
                 — pass implements rdm:plan/<slug>",
                worktree.key
            )));
        }
    };
    rdm_core::ops::plan::infer_implemented_plan(store, project, &item).map_err(core)
}

/// Every refusal of two inputs given together, as the command's flags
/// conflict.
fn conflicts(pairs: &[(&str, bool, &str, bool)]) -> Result<(), ExtensionError> {
    for (a, has_a, b, has_b) in pairs {
        if *has_a && *has_b {
            return Err(KIT.invalid_input(format!("{a} cannot be combined with {b}")));
        }
    }
    Ok(())
}

/// `review update`'s applied commit `sha` resolved for a review of
/// `target`: in the plan repo through the store, and in the workspace's
/// source role, as the command looks for it, with the command's refusal
/// when it resolves in neither.
fn applied_commit_in(
    store: &HostStore<'_>,
    target: &ReviewTarget,
    sha: &str,
) -> Result<(String, rdm_core::model::CommitRepo), ExtensionError> {
    use rdm_core::ops::reviews::AppliedCommitCandidate;
    use rdm_core::store::VersionedStore;

    let host = store.host_ref();
    let plan_resolve =
        |rev: &str| -> rdm_core::error::Result<Option<String>> { Ok(store.resolve_revision(rev)?) };
    let plan = match host.plan_location() {
        Some(location) if location.git_checkout => AppliedCommitCandidate::Checkout {
            path: location.path,
            resolve: &plan_resolve,
        },
        Some(location) => AppliedCommitCandidate::NotAGitCheckout(location.path),
        None => AppliedCommitCandidate::Unavailable(
            "the caller attached no plan repository location".to_string(),
        ),
    };
    let source_resolve = |rev: &str| -> rdm_core::error::Result<Option<String>> {
        host.repo_rev_parse(RepoRole::Source, rev)
            .map_err(|e| rdm_core::error::Error::Git(e.to_string()))
    };
    let source = match host.repo_location(RepoRole::Source) {
        Some(Ok(location))
            if location.git_checkout
                && host.repo_attached(RepoRole::Source, rdm_host::RepoFacet::Changes) =>
        {
            AppliedCommitCandidate::Checkout {
                path: location.path,
                resolve: &source_resolve,
            }
        }
        Some(Ok(location)) => AppliedCommitCandidate::NotAGitCheckout(location.path),
        Some(Err(reason)) => AppliedCommitCandidate::Unavailable(reason),
        None => AppliedCommitCandidate::Unavailable(
            "the caller attached no source repository".to_string(),
        ),
    };
    rdm_core::ops::reviews::resolve_applied_commit(target, sha, plan, source)
        .map_err(core)?
        .map_err(|refusal| KIT.invalid_input(refusal))
}

/// What a `change/` review's anchors read: the workspace's source role, or
/// why there is none.
fn anchor_source(host: &dyn Host) -> Result<Option<HostChangeSource<'_>>, String> {
    if host.repo_attached(RepoRole::Source, rdm_host::RepoFacet::Changes) {
        return Ok(Some(HostChangeSource::new(host, RepoRole::Source)));
    }
    match host.repo_location(RepoRole::Source) {
        Some(Err(reason)) => Err(reason),
        _ => Err("no source repository is attached to this call".to_string()),
    }
}

/// Review `review_id` as `review show` prints it, its `change/` anchors
/// read through the attached source.
fn review_now(
    store: &HostStore<'_>,
    project: &str,
    review_id: &str,
    no_body: bool,
) -> Result<Value, ExtensionError> {
    let source = anchor_source(store.host_ref());
    KIT.output(
        rdm_core::ops::reviews::review_view(
            store,
            project,
            review_id,
            no_body,
            source.as_ref().map(Option::as_ref).map_err(Clone::clone),
        )
        .map_err(core)?,
    )
}

/// `reviews` as `review list` prints them.
fn review_list(
    store: &HostStore<'_>,
    project: &str,
    reviews: &[(
        String,
        rdm_core::document::Document<rdm_core::model::Review>,
    )],
) -> Result<Value, ExtensionError> {
    let source = anchor_source(store.host_ref());
    KIT.output(
        reviews
            .iter()
            .map(|(id, doc)| {
                json::review_reading_to_json(
                    id,
                    doc,
                    rdm_core::ops::reviews::read_review(
                        store,
                        project,
                        &doc.frontmatter,
                        source.as_ref().map(Option::as_ref).map_err(Clone::clone),
                    ),
                )
            })
            .collect::<Vec<_>>(),
    )
}

impl Extension for ReviewsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    #[allow(clippy::too_many_lines)]
    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let actor = host.context().actor().map(str::to_string);
        let mut store = HostStore::new(host);
        match op {
            "review.blocked" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let items =
                    rdm_core::ops::review::blocked_phases(&store, &project).map_err(core)?;
                Ok(Value::Array(
                    items
                        .iter()
                        .map(|item| {
                            json!({
                                "identifier": item.identifier,
                                "project": item.project,
                                "title": item.title,
                                "reason": item.reason,
                            })
                        })
                        .collect(),
                ))
            }
            "review.list" => {
                let ListInput {
                    project,
                    on,
                    state,
                    verdict,
                    author,
                    mine,
                    open_comments,
                } = KIT.input(raw)?;
                conflicts(&[("mine", mine, "author", author.is_some())])?;
                let author = if mine {
                    Some(actor.ok_or_else(|| {
                        KIT.invalid_input("mine needs an actor in the call context")
                    })?)
                } else {
                    author
                };
                let target = on
                    .as_deref()
                    .map(|r| rdm_core::ops::reviews::parse_review_target_ref(&store, &project, r))
                    .transpose()
                    .map_err(core)?;
                let filtered = rdm_core::ops::reviews::query_reviews(
                    &store,
                    &project,
                    &ReviewFilter {
                        target,
                        state: KIT.parse::<ReviewState>(state)?,
                        verdict: KIT.parse::<Verdict>(verdict)?,
                        author,
                        open_comments,
                        ..Default::default()
                    },
                )
                .map_err(core)?;
                review_list(&store, &project, &filtered)
            }
            "review.requests" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let filtered =
                    rdm_core::ops::reviews::change_requests(&store, &project).map_err(core)?;
                review_list(&store, &project, &filtered)
            }
            "review.show" => {
                let ShowInput {
                    project,
                    review_id,
                    no_body,
                } = KIT.input(raw)?;
                review_now(&store, &project, &review_id, no_body)
            }
            "review.start" => {
                let StartInput {
                    project,
                    on,
                    base,
                    implements,
                    follows,
                    author,
                    body,
                } = KIT.input(raw)?;
                conflicts(&[("follows", follows.is_some(), "base", base.is_some())])?;
                let author = author.or(actor).ok_or_else(|| {
                    KIT.invalid_input("no review author: pass author, or call with an actor")
                })?;
                let parsed = rdm_core::ops::reviews::parse_review_target_ref(&store, &project, &on)
                    .map_err(core)?;
                let is_change = matches!(parsed, ReviewTarget::Change { .. });
                if !is_change {
                    if base.is_some() {
                        return Err(KIT.invalid_input(
                            "base only applies to a change review — start one on change/<sha> to \
                             use it",
                        ));
                    }
                    if implements.is_some() {
                        return Err(core(rdm_core::error::Error::ReviewImplementsNotApplicable(
                            parsed.label(),
                        )));
                    }
                    if follows.is_some() {
                        return Err(core(rdm_core::error::Error::ReviewFollowsNotApplicable(
                            parsed.label(),
                        )));
                    }
                }
                let (target, change_branch) = if is_change {
                    let followed_head = follows
                        .as_deref()
                        .map(|id| {
                            rdm_core::ops::reviews::followed_review_head(&store, &project, id)
                                .map(|head| (id, head))
                        })
                        .transpose()
                        .map_err(core)?;
                    let host = store.host_ref();
                    let source = change_source(host)?;
                    let config_default = if followed_head.is_some() {
                        String::new()
                    } else {
                        rdm_extkit::status::default_branch(KIT, &store, &project)?
                    };
                    rdm_core::ops::reviews::change_target(
                        &store,
                        &project,
                        &source,
                        &parsed,
                        base.as_deref(),
                        followed_head
                            .as_ref()
                            .map(|(id, head)| (*id, head.as_str())),
                        &config_default,
                    )
                    .map_err(core)?
                } else {
                    (parsed, None)
                };
                let implements_ref = match (is_change, follows.is_some()) {
                    (false, _) => None,
                    (true, true) => implements
                        .as_deref()
                        .map(rdm_core::ops::plan::parse_implements_reference)
                        .transpose()
                        .map_err(core)?,
                    (true, false) => Some(match implements.as_deref() {
                        Some(raw) => {
                            rdm_core::ops::plan::parse_implements_reference(raw).map_err(core)?
                        }
                        None => implemented_by_checkout(&store, &project)?,
                    }),
                };
                let doc = rdm_core::ops::reviews::create_review(
                    &mut store,
                    CreateReview {
                        project: &project,
                        author: &author,
                        target,
                        body: body.as_deref(),
                        implements: implements_ref.map(ReviewTarget::from),
                        change_branch,
                        follows: follows.as_deref(),
                    },
                )
                .map_err(core)?;
                let id = doc.frontmatter.id.clone();
                KIT.output(json::review_to_json(&id, &doc, &[], &[], &[]))
            }
            "review.comment" => {
                let CommentInput {
                    project,
                    review_id,
                    quote,
                    path,
                    occurrence,
                    near_line,
                    line,
                    doc,
                    anchor_state,
                    intended_path,
                    document,
                    on_anchor_failure,
                    body,
                } = KIT.input(raw)?;
                let has_quote = quote.is_some();
                for (name, given) in [
                    ("path", path.is_some()),
                    ("occurrence", occurrence.is_some()),
                    ("near_line", near_line.is_some()),
                ] {
                    if given && !has_quote {
                        return Err(KIT.invalid_input(format!("{name} requires quote")));
                    }
                }
                conflicts(&[
                    (
                        "near_line",
                        near_line.is_some(),
                        "occurrence",
                        occurrence.is_some(),
                    ),
                    ("line", line.is_some(), "quote", has_quote),
                    (
                        "line",
                        line.is_some(),
                        "anchor_state",
                        anchor_state.is_some(),
                    ),
                    (
                        "line",
                        line.is_some(),
                        "intended_path",
                        intended_path.is_some(),
                    ),
                    ("anchor_state", anchor_state.is_some(), "quote", has_quote),
                    ("intended_path", intended_path.is_some(), "quote", has_quote),
                    ("document", document.is_some(), "quote", has_quote),
                    ("document", document.is_some(), "path", path.is_some()),
                    ("document", document.is_some(), "line", line.is_some()),
                    (
                        "document",
                        document.is_some(),
                        "intended_path",
                        intended_path.is_some(),
                    ),
                    (
                        "document",
                        document.is_some(),
                        "on_anchor_failure",
                        on_anchor_failure.is_some(),
                    ),
                    (
                        "on_anchor_failure",
                        on_anchor_failure.is_some(),
                        "anchor_state",
                        anchor_state.is_some(),
                    ),
                ])?;
                if on_anchor_failure.is_some() && !has_quote && line.is_none() && path.is_none() {
                    return Err(KIT.invalid_input("on_anchor_failure requires an anchor request"));
                }
                let review_doc = rdm_core::ops::reviews::get_review(&store, &project, &review_id)
                    .map_err(core)?;
                if review_doc.frontmatter.state != ReviewState::Draft {
                    return Err(core(rdm_core::error::Error::ReviewNotDraft(
                        review_id.clone(),
                    )));
                }
                let doc_scope = match &doc {
                    None => None,
                    Some(reference) => match &review_doc.frontmatter.target {
                        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => Some(
                            rdm_core::ops::reviews::parse_comment_doc_ref(
                                &store, &project, roadmap, reference,
                            )
                            .map_err(core)?,
                        ),
                        _ => return Err(core(rdm_core::error::Error::CommentDocNotApplicable)),
                    },
                };
                let document = document
                    .as_deref()
                    .map(|r| rdm_core::ops::reviews::parse_review_target_ref(&store, &project, r))
                    .transpose()
                    .map_err(core)?;
                let Some(body) = rdm_core::ops::reviews::nonblank(Some(body)) else {
                    return Err(KIT.invalid_input("comment body must not be empty"));
                };
                let needs_source =
                    matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. })
                        && (has_quote || path.is_some());
                // The anchor's source reads go through the host the write
                // needs too: they are made once now, recorded, and replayed
                // while the comment is written.
                let anchor = if needs_source {
                    let ReviewTarget::Change { head, base } = &review_doc.frontmatter.target else {
                        unreachable!("needs_source implies a change review");
                    };
                    let host = store.host_ref();
                    let source = change_source(host)?;
                    let recording = rdm_extkit::replay::Recording::new(&source);
                    // Its outcome is the write's: only the reads matter here.
                    let _ = rdm_core::change::derive_change_anchor(
                        &recording,
                        head,
                        base.as_deref(),
                        quote.as_deref(),
                        path.as_deref(),
                        occurrence
                            .map(QuoteSelector::Occurrence)
                            .or(near_line.map(QuoteSelector::NearLine)),
                    );
                    Some(recording.replay())
                } else {
                    None
                };
                let mode = KIT
                    .parse::<OnAnchorFailure>(on_anchor_failure)?
                    .unwrap_or_default();
                let selector = occurrence
                    .map(QuoteSelector::Occurrence)
                    .or(near_line.map(QuoteSelector::NearLine));
                let added = rdm_core::ops::reviews::add_comment_with_anchor(
                    &mut store,
                    anchor.as_ref(),
                    AddComment {
                        project: &project,
                        review_id: &review_id,
                        body: &body,
                        doc: doc_scope,
                        anchor: None,
                        anchor_state: KIT.parse::<AnchorState>(anchor_state)?,
                        intended_path: intended_path.as_deref(),
                        document,
                    },
                    AnchorRequest {
                        quote: quote.as_deref(),
                        path: path.as_deref(),
                        selector,
                        lines: KIT.parse::<LineRange>(line)?,
                    },
                    mode,
                )
                .map_err(core)?;
                KIT.output(json::comment_added_to_json(
                    &review_id,
                    &added.doc,
                    added.comment_id,
                ))
            }
            "review.submit" => {
                let SubmitInput {
                    project,
                    review_id,
                    verdict,
                    body,
                } = KIT.input(raw)?;
                let verdict = KIT.parse::<Verdict>(Some(verdict))?;
                if body.as_deref().is_some_and(|b| b.trim().is_empty()) {
                    let existing = rdm_core::ops::reviews::get_review(&store, &project, &review_id)
                        .map_err(core)?;
                    if rdm_core::ops::reviews::blank_summary_refused(
                        body.as_deref(),
                        &existing.body,
                    ) {
                        return Err(KIT.invalid_input(
                            "refusing to replace the review's non-empty summary with a blank body",
                        ));
                    }
                }
                if let Some(b) = rdm_core::ops::reviews::nonblank(body) {
                    rdm_core::ops::reviews::set_summary(
                        &mut store,
                        &project,
                        &review_id,
                        BodyUpdate::Set(b),
                    )
                    .map_err(core)?;
                }
                rdm_core::ops::reviews::submit_review(&mut store, &project, &review_id, verdict)
                    .map_err(core)?;
                review_now(&store, &project, &review_id, false)
            }
            "review.update" => {
                let UpdateInput {
                    project,
                    review_id,
                    state,
                    comment,
                    status,
                    applied_commit,
                    reply,
                } = KIT.input(raw)?;
                if comment.is_none() && (status.is_some() || reply.is_some()) {
                    return Err(KIT.invalid_input("status and reply require comment"));
                }
                if state.is_none() && comment.is_none() {
                    return Err(KIT.invalid_input(
                        "nothing to update — pass state and/or comment with status, \
                         applied_commit or reply",
                    ));
                }
                if comment.is_some()
                    && status.is_none()
                    && applied_commit.is_none()
                    && reply.is_none()
                {
                    return Err(KIT.invalid_input(
                        "pass at least one of status, applied_commit or reply with comment",
                    ));
                }
                let resolved_applied_commit = match applied_commit.as_deref() {
                    Some(sha) => {
                        let review_doc =
                            rdm_core::ops::reviews::get_review(&store, &project, &review_id)
                                .map_err(core)?;
                        Some(applied_commit_in(
                            &store,
                            &review_doc.frontmatter.target,
                            sha,
                        )?)
                    }
                    None => None,
                };
                let status = KIT.parse::<ReviewCommentStatus>(status)?;
                let transition = match state.as_deref() {
                    None => None,
                    Some("addressed") => Some(ReviewTransition::Addressed),
                    Some("dismissed") => Some(ReviewTransition::Dismissed),
                    Some(other) => {
                        return Err(KIT.invalid_input(format!(
                            "state '{other}' is not one of addressed, dismissed"
                        )));
                    }
                };
                if let Some(comment_id) = comment {
                    rdm_core::ops::reviews::update_comment(
                        &mut store,
                        UpdateComment {
                            project: &project,
                            review_id: &review_id,
                            comment_id,
                            status,
                            applied_commit: resolved_applied_commit
                                .as_ref()
                                .map(|(sha, _)| sha.as_str()),
                            applied_commit_repo: resolved_applied_commit
                                .as_ref()
                                .map(|(_, repo)| *repo),
                            reply: reply.as_deref(),
                            ..Default::default()
                        },
                    )
                    .map_err(core)?;
                }
                if let Some(transition) = transition {
                    rdm_core::ops::reviews::update_review(
                        &mut store, &project, &review_id, transition,
                    )
                    .map_err(core)?;
                }
                review_now(&store, &project, &review_id, false)
            }
            "review.source" => {
                let SourceInput {
                    project,
                    on,
                    source,
                    base,
                    expected_head,
                    expected_branch,
                    no_code,
                } = KIT.input(raw)?;
                let target = rdm_core::ops::reviews::parse_review_target_ref(&store, &project, &on)
                    .map_err(core)?;
                let item = match rdm_core::link::parse(&format!("rdm:{}", target.label())) {
                    Ok(rdm_core::link::Link::Doc(doc)) => ItemRef::from_doc_ref(&doc),
                    _ => None,
                }
                .ok_or_else(|| KIT.invalid_input("review source requires an item"))?;
                let default_branch = rdm_extkit::status::default_branch(KIT, &store, &project)?;
                let ports = rdm_extkit::status::StatusPorts::new(store.host_ref());
                let (_, identity) = rdm_core::ops::status_write::bind_source(
                    &store,
                    &project,
                    &item,
                    &rdm_core::ops::status_write::SourceBinding {
                        path: source,
                        base,
                        expected_head,
                        expected_branch,
                        no_code,
                    },
                    &default_branch,
                    no_code,
                    &ports.source_worktrees(),
                )
                .map_err(status_error)?;
                KIT.output(identity)
            }
            "review.pending" | "review.restamp" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let items =
                    rdm_core::ops::review::pending_review_items(&store, &project).map_err(core)?;
                let host = store.host_ref();
                let checkout = host.repo_attached(RepoRole::Checkout, rdm_host::RepoFacet::Changes);
                let branch = if checkout {
                    host.repo_current_branch(RepoRole::Checkout).ok().flatten()
                } else {
                    None
                };
                let in_scope =
                    rdm_core::ops::review::filter_in_scope(items, branch.as_deref(), &|sha| {
                        rdm_extkit::status::is_ancestor(host, sha, "HEAD").unwrap_or(true)
                    });
                if op == "review.pending" {
                    return Ok(Value::Array(
                        in_scope
                            .iter()
                            .map(rdm_core::ops::review::pending_item_json)
                            .collect(),
                    ));
                }
                let head = if checkout {
                    host.repo_rev_parse(RepoRole::Checkout, "HEAD")
                        .ok()
                        .flatten()
                } else {
                    None
                };
                let restamped =
                    rdm_core::ops::review::restamps(in_scope, head.as_deref(), branch.as_deref());
                for item in &restamped {
                    rdm_core::ops::review::restamp(
                        &mut store,
                        &project,
                        item,
                        head.as_deref().unwrap_or_default(),
                    )
                    .map_err(core)?;
                }
                Ok(rdm_core::ops::review::restamps_json(
                    &project,
                    head.as_deref(),
                    &restamped,
                ))
            }
            "review.delete" => {
                let DeleteInput {
                    project,
                    review_id,
                    force,
                } = KIT.input(raw)?;
                rdm_core::ops::reviews::delete_review(&mut store, &project, &review_id, force)
                    .map_err(core)?;
                Ok(json!({ "deleted": format!("review/{review_id}") }))
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::builtin_kinds::builtin();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(ReviewsExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in operations() {
            assert_eq!(
                host.operation(&op.name).map(|(ext, _)| ext),
                Some("reviews")
            );
        }
    }
}
