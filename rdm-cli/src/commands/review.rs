use std::path::Path;

use anyhow::{Context, Result, bail};
use rdm_core::anchor::QuoteSelector;
use rdm_core::config::{Config, GlobalConfig};
use rdm_core::document::Document;
use rdm_core::model::{PhaseStatus, Review, ReviewState, ReviewTarget, TaskStatus};
use rdm_core::ops::review::{PendingReviewItem, PendingReviewKind};
use rdm_core::ops::reviews::{
    AddComment, AnchorRequest, CreateReview, OnAnchorFailure, ReviewFilter, UpdateComment,
};
use rdm_core::ops::{BodyUpdate, TagsUpdate};
use rdm_core::{display, json};

use super::{commit_mutation, maybe_print_uncommitted_hint, resolve_review_body};
use crate::paths;
use crate::table;
use crate::{AppStore, OutputFormat, ReviewCommand};
use rdm_core::item_ref::ItemRef;

/// Filters `items` to those in scope for the checkout rooted at `cwd`.
///
/// Scope is decided by branch identity first (an item's stamped `review_branch`
/// must equal the checkout's current branch), falling back to SHA reachability
/// for items with no branch stamp or when the checkout's branch is unresolvable.
/// Any git error fails open so work is never silently hidden. This is the single
/// scoping rule shared by `review pending` and `review restamp`.
fn filter_in_scope(items: Vec<PendingReviewItem>, cwd: &Path) -> Vec<PendingReviewItem> {
    let current_branch = rdm_git::current_branch_at(cwd).ok().flatten();
    // SHA-reachability fallback: keep an item whose stamped sha is reachable
    // from HEAD, keep unstamped items, and fail open on any git error — a
    // transient git state must never hide work from review.
    let sha_reachable = |item: &PendingReviewItem| match &item.review_sha {
        None => true,
        Some(sha) => rdm_git::is_ancestor_of_head_at(cwd, sha).unwrap_or(true),
    };
    items
        .into_iter()
        .filter(
            |item| match (&item.review_branch, current_branch.as_deref()) {
                // A branch is checked out and the item is branch-stamped:
                // exact identity match keeps roadmaps perfectly isolated.
                (Some(branch), Some(cur)) => cur == branch.as_str(),
                // Branch-stamped, but the firing checkout has no resolvable
                // branch (detached HEAD, a non-repo cwd, or git unavailable):
                // identity can't be compared, so fall back to SHA reachability
                // and fail open rather than hiding stamped work.
                (Some(_), None) => sha_reachable(item),
                // Legacy item with no stamped branch: SHA-reachability fallback
                // so nothing pre-stamp is ever dropped.
                (None, _) => sha_reachable(item),
            },
        )
        .collect()
}

/// Runs `rdm review` subcommands.
///
/// # Errors
///
/// Returns an error if the project cannot be resolved, the pending-review
/// listing fails, the current directory cannot be read, a restamp mutation
/// fails, or serialization fails.
pub fn run(
    command: ReviewCommand,
    store: &mut AppStore,
    root: &Path,
    repo_config: &Config,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
    format: OutputFormat,
) -> Result<()> {
    match command {
        ReviewCommand::Source {
            on,
            source,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let target = rdm_core::ops::reviews::parse_review_target_ref(store, &project, &on)?;
            let item = match rdm_core::link::parse(&format!("rdm:{}", target.label()))? {
                rdm_core::link::Link::Doc(doc) => rdm_core::item_ref::ItemRef::from_doc_ref(&doc)
                    .context("review source requires an item")?,
                _ => bail!("review source requires an item"),
            };
            let (_, identity) = super::resolve_source_args(
                store,
                &project,
                &source,
                &item,
                &project_default_branch(&project, raw_repo_config, global_config)?,
                None,
                // A no-code report reviews no committed range, so a moved
                // head is reported (`headMovedFrom`) rather than refused.
                source.no_code,
            )?;
            println!("{}", serde_json::to_string_pretty(&identity)?);
        }
        ReviewCommand::Pending { project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let items = rdm_core::ops::review::pending_review_items(store, &project)
                .context("failed to list pending-review items")?;

            let cwd = std::env::current_dir().context("failed to read current directory")?;
            let in_scope = filter_in_scope(items, &cwd);

            match format {
                OutputFormat::Json => {
                    let arr: Vec<_> = in_scope
                        .iter()
                        .map(|item| {
                            serde_json::json!({
                                "kind": kind_str(item.kind),
                                "identifier": item.identifier,
                                "project": item.project,
                                "title": item.title,
                                "branch": item.review_branch,
                                "review_sha": item.review_sha,
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&arr)
                            .context("failed to serialize pending-review items")?
                    );
                }
                _ => {
                    if in_scope.is_empty() {
                        println!("No items pending review.");
                    } else {
                        for item in &in_scope {
                            println!(
                                "{} {}  {}",
                                kind_str(item.kind),
                                item.identifier,
                                item.title
                            );
                        }
                    }
                }
            }
        }
        ReviewCommand::Restamp { project } => {
            // Wiring this to run fail-open immediately before every `review
            // pending` call (in the Stop hook / Pi extension) makes the *net*
            // effect equivalent to self-healing scope. It is nonetheless a
            // separate command rather than a side effect of `pending`: keeping
            // the plan-repo mutation isolated behind an explicit verb preserves
            // the architectural rule that `pending` is a pure read (no surprise
            // commits / staged diffs for anyone scripting it).
            let project = paths::resolve_project(project, repo_config)?;
            let items = rdm_core::ops::review::pending_review_items(store, &project)
                .context("failed to list pending-review items")?;

            let cwd = std::env::current_dir().context("failed to read current directory")?;
            let in_scope = filter_in_scope(items, &cwd);

            // Resolve the current source-repo HEAD/branch we will stamp toward.
            // If HEAD is unresolvable (no commit, non-repo cwd, git missing),
            // restamp is a no-op — fail open, never error the hook path.
            let sha = rdm_git::head_commit_info_at(&cwd)
                .ok()
                .flatten()
                .map(|c| c.sha);
            let branch = rdm_git::current_branch_at(&cwd).ok().flatten();

            // Each entry records the kind, identifier, and the *effective* branch
            // actually stamped (which may be the item's preserved branch, not the
            // unresolved current one) so the JSON output reports the truth.
            let mut restamped: Vec<(PendingReviewKind, String, Option<String>)> = Vec::new();
            if let Some(sha) = sha.clone() {
                for item in in_scope {
                    // Never downgrade an existing branch stamp: when the current
                    // checkout has no resolvable branch (detached HEAD, etc.) but
                    // the item passed scope via the SHA-reachability fallback,
                    // preserve its stamped branch rather than overwriting it with
                    // `None` — otherwise a sibling branch sharing history would
                    // pick the item up, the exact cross-branch leakage that
                    // branch-identity scoping prevents. We still refresh the SHA.
                    let target_branch = branch.clone().or_else(|| item.review_branch.clone());
                    // Idempotency guard: skip items already stamped at the
                    // current HEAD and (effective) branch so the hook's per-turn
                    // call generates no plan-repo write or commit churn.
                    if item.review_sha.as_deref() == Some(sha.as_str())
                        && item.review_branch == target_branch
                    {
                        continue;
                    }
                    let identifier = item.identifier.clone();
                    let kind = item.kind;
                    match kind {
                        PendingReviewKind::Phase => {
                            let Some((roadmap, stem)) = identifier.split_once('/') else {
                                continue;
                            };
                            let roadmap = roadmap.to_string();
                            let stem = stem.to_string();
                            let sha = sha.clone();
                            let branch = target_branch.clone();
                            commit_mutation(store, "failed to restamp phase", |s| {
                                // Deliberately UNGATED: the `rdm review restamp`
                                // path writes `NeedsReview`, which the `reviewed`
                                // gate never guards. Gating it would be inert and
                                // would put the `cli_loops::worktree_review`
                                // test at risk.
                                rdm_core::ops::phase::update_phase(
                                    s,
                                    &project,
                                    &roadmap,
                                    &stem,
                                    Some(PhaseStatus::NeedsReview),
                                    TagsUpdate::Keep,
                                    BodyUpdate::Keep,
                                    None,
                                    Some(sha),
                                    branch,
                                    None,
                                    rdm_core::ops::TitleUpdate::Keep,
                                )
                            })?;
                        }
                        PendingReviewKind::Task => {
                            let slug = identifier.clone();
                            let sha = sha.clone();
                            let branch = target_branch.clone();
                            commit_mutation(store, "failed to restamp task", |s| {
                                // Deliberately UNGATED: same restamp path, writing
                                // `NeedsReview`.
                                rdm_core::ops::task::update_task(
                                    s,
                                    &project,
                                    &slug,
                                    Some(TaskStatus::NeedsReview),
                                    None,
                                    TagsUpdate::Keep,
                                    BodyUpdate::Keep,
                                    None,
                                    Some(sha),
                                    branch,
                                    None,
                                    rdm_core::ops::TitleUpdate::Keep,
                                )
                            })?;
                        }
                    }
                    restamped.push((kind, identifier, target_branch));
                }
            }

            match format {
                OutputFormat::Json => {
                    let arr: Vec<_> = restamped
                        .iter()
                        .map(|(kind, identifier, item_branch)| {
                            serde_json::json!({
                                "kind": kind_str(*kind),
                                "identifier": identifier,
                                "project": project,
                                "sha": sha,
                                "branch": item_branch,
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&arr)
                            .context("failed to serialize restamped items")?
                    );
                }
                _ => {
                    if restamped.is_empty() {
                        println!("Nothing to restamp.");
                    } else {
                        let sha_display = sha.as_deref().unwrap_or("(unknown)");
                        for (kind, identifier, _branch) in &restamped {
                            println!(
                                "restamped {} {} -> {}",
                                kind_str(*kind),
                                identifier,
                                sha_display
                            );
                        }
                    }
                }
            }
        }
        ReviewCommand::Blocked { project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let items = rdm_core::ops::review::blocked_phases(store, &project)
                .context("failed to list blocked phases")?;

            match format {
                OutputFormat::Json => {
                    let arr: Vec<_> = items
                        .iter()
                        .map(|item| {
                            serde_json::json!({
                                "identifier": item.identifier,
                                "project": item.project,
                                "title": item.title,
                                "reason": item.reason,
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&arr)
                            .context("failed to serialize blocked phases")?
                    );
                }
                _ => {
                    if items.is_empty() {
                        println!("No blocked phases.");
                    } else {
                        for item in &items {
                            let reason = item.reason.as_deref().unwrap_or("(no reason recorded)");
                            println!("phase {}  {}  — {}", item.identifier, item.title, reason);
                        }
                    }
                }
            }
        }
        ReviewCommand::Start {
            on,
            base,
            implements,
            follows,
            author,
            project,
            body,
            no_edit,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let author = paths::resolve_review_author(author)?;
            let body = resolve_review_body(body, no_edit)?;
            let parsed = rdm_core::ops::reviews::parse_review_target_ref(store, &project, &on)
                .context("failed to resolve review target")?;
            let is_change = matches!(parsed, ReviewTarget::Change { .. });
            if !is_change {
                if base.is_some() {
                    bail!(
                        "--base only applies to a change review — pass --on change/<sha> to use it"
                    );
                }
                if implements.is_some() {
                    return Err(anyhow::Error::new(
                        rdm_core::error::Error::ReviewImplementsNotApplicable(parsed.label()),
                    ));
                }
                if follows.is_some() {
                    return Err(anyhow::Error::new(
                        rdm_core::error::Error::ReviewFollowsNotApplicable(parsed.label()),
                    ));
                }
            }
            let (target, change_branch) = match (is_change, follows.as_deref()) {
                (false, _) => (parsed, None),
                // A follow-up's base is the followed review's head, never
                // `--base` (clap rejects the pair) and never a merge base.
                (true, Some(followed_id)) => {
                    resolve_follow_up_target(store, &project, &parsed, followed_id)?
                }
                (true, None) => resolve_change_target(
                    store,
                    &project,
                    raw_repo_config,
                    global_config,
                    &parsed,
                    base.as_deref(),
                )?,
            };
            let implements_ref = match (is_change, follows.is_some()) {
                (false, _) => None,
                // A follow-up inherits the followed review's plan, so nothing
                // is inferred from the worktree: an explicit value is passed
                // through for core to compare, and an omitted one stays
                // omitted.
                (true, true) => implements
                    .as_deref()
                    .map(rdm_core::ops::plan::parse_implements_reference)
                    .transpose()?,
                (true, false) => resolve_implements(store, &project, implements.as_deref())?,
            };
            let doc = commit_mutation(store, "failed to start review", |s| {
                rdm_core::ops::reviews::create_review(
                    s,
                    CreateReview {
                        project: &project,
                        author: &author,
                        target: target.clone(),
                        body: body.as_deref(),
                        implements: implements_ref.clone().map(ReviewTarget::from),
                        change_branch: change_branch.clone(),
                        follows: follows.as_deref(),
                    },
                )
            })?;
            let id = doc.frontmatter.id.clone();
            match format {
                OutputFormat::Json => println!(
                    "{}",
                    serde_json::to_string_pretty(&json::review_to_json(&id, &doc, &[], &[], &[]))
                        .context("failed to serialize review")?
                ),
                _ => println!(
                    "Started review '{id}' on {} (draft)",
                    doc.frontmatter.target.label()
                ),
            }
        }
        ReviewCommand::Comment {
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
            no_edit,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let review_doc = rdm_core::ops::reviews::get_review(store, &project, &review_id)
                .context("failed to load review")?;
            // Fail early with core's lifecycle error so a submitted review
            // rejects the comment before any quote-derivation work.
            if review_doc.frontmatter.state != ReviewState::Draft {
                return Err(anyhow::Error::new(rdm_core::error::Error::ReviewNotDraft(
                    review_id.clone(),
                )));
            }
            let doc_scope = match &doc {
                None => None,
                Some(reference) => match &review_doc.frontmatter.target {
                    ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => Some(
                        rdm_core::ops::reviews::parse_comment_doc_ref(
                            store, &project, roadmap, reference,
                        )
                        .context("failed to resolve --doc")?,
                    ),
                    _ => {
                        return Err(anyhow::Error::new(
                            rdm_core::error::Error::CommentDocNotApplicable,
                        ));
                    }
                },
            };
            // Parsed here so a phase number is stored as its stem; where a
            // document may appear is core's to refuse.
            let document = document
                .as_deref()
                .map(|reference| {
                    rdm_core::ops::reviews::parse_review_target_ref(store, &project, reference)
                        .context("failed to resolve --document")
                })
                .transpose()?;
            let Some(body) = resolve_review_body(body, no_edit)?.filter(|b| !b.trim().is_empty())
            else {
                bail!("comment body must not be empty — pass --body <text>");
            };
            // Only a change review that asks for an anchor reads the source
            // repository; discovery failing is environmental and review-wide,
            // so it stays an error even under the fall-back mode.
            let needs_source = matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. })
                && (quote.is_some() || path.is_some());
            let source = discover_anchor_source(store, &project, needs_source)?;
            let mode = on_anchor_failure.unwrap_or_default();
            // Clap's `conflicts_with` guarantees at most one is set.
            let selector = occurrence
                .map(QuoteSelector::Occurrence)
                .or(near_line.map(QuoteSelector::NearLine));
            let added = commit_mutation(store, "failed to add comment", |s| {
                rdm_core::ops::reviews::add_comment_with_anchor(
                    s,
                    source.as_ref(),
                    AddComment {
                        project: &project,
                        review_id: &review_id,
                        body: &body,
                        doc: doc_scope,
                        anchor: None,
                        anchor_state,
                        intended_path: intended_path.as_deref(),
                        document,
                    },
                    AnchorRequest {
                        quote: quote.as_deref(),
                        path: path.as_deref(),
                        selector,
                        lines: line,
                    },
                    mode,
                )
            })?;
            match mode {
                OnAnchorFailure::Refuse => {
                    println!("Added comment {} to review '{review_id}'", added.comment_id);
                }
                OnAnchorFailure::WholeDocument => {
                    if let Some(refusal) = &added.refusal {
                        eprintln!("warning: anchor refused ({refusal}); stored whole-document");
                    }
                    println!(
                        "{}",
                        serde_json::to_string(&json::comment_added_to_json(
                            &review_id,
                            &added.doc,
                            added.comment_id,
                        ))
                        .context("failed to serialize the added comment")?
                    );
                }
            }
        }
        ReviewCommand::Submit {
            review_id,
            verdict,
            body,
            no_edit,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            // A blank --body (empty or whitespace-only) is never persisted
            // as the summary. Against an existing non-empty summary it is
            // refused (the anti-clobber convention); otherwise it is
            // treated as "no summary given". The trim stays confined to
            // this call site (and the comment arm) instead of living in
            // `BodyUpdate::apply`, whose exact-emptiness semantics other
            // entities (task/phase/roadmap update) already depend on.
            let raw_body = resolve_review_body(body, no_edit)?;
            let blank_body_given = raw_body.as_deref().is_some_and(|b| b.trim().is_empty());
            let body = raw_body.filter(|b| !b.trim().is_empty());
            if blank_body_given {
                let existing = rdm_core::ops::reviews::get_review(store, &project, &review_id)
                    .context("failed to load review")?;
                if !existing.body.trim().is_empty() {
                    bail!(
                        "refusing to replace the review's non-empty summary with a blank --body — pass non-empty text, or omit --body to keep the existing summary"
                    );
                }
            }
            let doc = commit_mutation(store, "failed to submit review", |s| {
                if let Some(b) = &body {
                    rdm_core::ops::reviews::set_summary(
                        s,
                        &project,
                        &review_id,
                        BodyUpdate::Set(b.clone()),
                    )?;
                }
                rdm_core::ops::reviews::submit_review(s, &project, &review_id, Some(verdict))
            })
            .map_err(|e| map_blank_summary(e, blank_body_given))?;
            println!(
                "Submitted review '{review_id}' with verdict {}",
                doc.frontmatter
                    .verdict
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            );
        }
        ReviewCommand::List {
            on,
            state,
            verdict,
            author,
            mine,
            open_comments,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let author = if mine {
                Some(paths::resolve_review_author(None)?)
            } else {
                author
            };
            let target = match &on {
                Some(reference) => Some(
                    rdm_core::ops::reviews::parse_review_target_ref(store, &project, reference)
                        .context("failed to resolve --on target")?,
                ),
                None => None,
            };
            let filtered = rdm_core::ops::reviews::query_reviews(
                store,
                &project,
                &ReviewFilter {
                    target,
                    state,
                    verdict,
                    author,
                    open_comments,
                    ..Default::default()
                },
            )
            .context("failed to list reviews")?;
            render_review_list(store, &project, &filtered, format)?;
        }
        ReviewCommand::Requests { project } => {
            let project = paths::resolve_project(project, repo_config)?;
            let filtered = rdm_core::ops::reviews::change_requests(store, &project)
                .context("failed to list change requests")?;
            render_review_list(store, &project, &filtered, format)?;
        }
        ReviewCommand::Show {
            review_id,
            no_body,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut doc = rdm_core::ops::reviews::get_review(store, &project, &review_id)
                .context("failed to load review")?;
            let reading = resolve_all(store, &project, &doc);
            if no_body {
                doc.body = String::new();
                for comment in &mut doc.frontmatter.comments {
                    comment.body = String::new();
                }
            }
            match format {
                OutputFormat::Human => print!(
                    "{}",
                    display::format_review_detail(
                        &review_id,
                        &doc,
                        &reading.resolutions,
                        &reading.comment_notes,
                        reading.source_note.as_deref()
                    )
                ),
                OutputFormat::Markdown => print!(
                    "{}",
                    display::format_review_detail_md(
                        &review_id,
                        &doc,
                        &reading.resolutions,
                        &reading.comment_notes,
                        reading.source_note.as_deref()
                    )
                ),
                OutputFormat::Json => print_review_json(&review_id, &doc, reading)?,
                OutputFormat::Table => bail!(
                    "--format table is not supported for 'review show'; use --format human, --format json, --format markdown, or omit --format"
                ),
            }
            maybe_print_uncommitted_hint(store);
        }
        ReviewCommand::Update {
            review_id,
            state,
            comment,
            status,
            applied_commit,
            reply,
            no_edit: _,
            project,
        } => {
            if state.is_none() && comment.is_none() {
                bail!(
                    "nothing to update — pass --state <addressed|dismissed> and/or --comment <n> with --status/--applied-commit/--reply"
                );
            }
            if let Some(comment_id) = comment
                && status.is_none()
                && applied_commit.is_none()
                && reply.is_none()
            {
                bail!(
                    "pass at least one of --status, --applied-commit, or --reply with --comment {comment_id}"
                );
            }
            let project = paths::resolve_project(project, repo_config)?;
            // `--applied-commit` is resolved (format + existence, in the
            // repository the review's target kind implies, then in the other
            // one) before the mutation starts, so a SHA that fails validation
            // never reaches `update_comment`. The resolved full SHA is what
            // gets stored — not the operator's literal, possibly-abbreviated,
            // input — together with the repository it resolved in.
            let resolved_applied_commit = match applied_commit.as_deref() {
                Some(sha) => {
                    let review_doc =
                        rdm_core::ops::reviews::get_review(store, &project, &review_id)
                            .context("failed to load review to resolve --applied-commit")?;
                    Some(super::resolve_applied_commit(
                        store,
                        &project,
                        root,
                        &review_doc.frontmatter.target,
                        sha,
                    )?)
                }
                None => None,
            };
            let doc = commit_mutation(store, "failed to update review", |s| {
                if let Some(comment_id) = comment {
                    rdm_core::ops::reviews::update_comment(
                        s,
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
                    )?;
                }
                match state {
                    Some(transition) => rdm_core::ops::reviews::update_review(
                        s,
                        &project,
                        &review_id,
                        transition.into(),
                    ),
                    None => rdm_core::ops::reviews::get_review(s, &project, &review_id),
                }
            })?;
            match format {
                OutputFormat::Json => {
                    let reading = resolve_all(store, &project, &doc);
                    print_review_json(&review_id, &doc, reading)?;
                }
                _ => println!(
                    "Updated review '{review_id}' → state: {}",
                    doc.frontmatter.state
                ),
            }
        }
        ReviewCommand::Delete {
            review_id,
            force,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            commit_mutation(store, "failed to delete review", |s| {
                rdm_core::ops::reviews::delete_review(s, &project, &review_id, force)
            })
            .map_err(map_delete_not_draft)?;
            println!("Deleted review '{review_id}' from project '{project}'");
        }
    }
    Ok(())
}

/// Builds a review's JSON from its resolution pass: every comment's
/// resolution, note and target, plus the source note. The one shape
/// `review show`, `review update` and `review list` emit.
fn review_json(
    review_id: &str,
    doc: &Document<Review>,
    reading: rdm_core::ops::reviews::ReviewResolution,
) -> json::ReviewJson {
    json::review_to_json(
        review_id,
        doc,
        &reading.resolutions,
        &reading.comment_notes,
        &reading.targets,
    )
    .with_source_note(reading.source_note)
}

/// Prints one review as [`review_json`] builds it.
fn print_review_json(
    review_id: &str,
    doc: &Document<Review>,
    reading: rdm_core::ops::reviews::ReviewResolution,
) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(&review_json(review_id, doc, reading))
            .context("failed to serialize review")?
    );
    Ok(())
}

/// Runs the shared per-review read — resolutions, per-comment notes, the
/// source note, and every comment's target — through
/// [`rdm_core::ops::reviews::resolve_review`].
///
/// Core owns the whole read, including the dispatch on the review's target
/// kind and the fail-open targets when there is no source. What stays in the
/// CLI is the one thing core cannot do: asking the invoking environment
/// *which* checkout to read, and saying why there is none when discovery
/// fails.
///
/// The read path **degrades, never fails**: with no source repo reachable at
/// all every change comment comes back unresolved with an empty notes slice,
/// still carries a target (its intended file, unverified, or the commit), and
/// the returned source note says why — the same policy `rdm link check`'s
/// `path_verification_skipped` established. (The write path — `review
/// comment --path` — fails loudly instead; a new anchor derived against
/// nothing would be a lie.)
fn resolve_all(
    store: &AppStore,
    project: &str,
    doc: &Document<Review>,
) -> rdm_core::ops::reviews::ReviewResolution {
    use rdm_core::ops::reviews::resolve_review;
    use rdm_core::source::MemorySourceRepo;

    let review = &doc.frontmatter;
    // `MemorySourceRepo` only names the type of `None`; it is never built.
    let no_source = None::<&MemorySourceRepo>;
    if !matches!(review.target, ReviewTarget::Change { .. }) {
        return resolve_review(store, project, review, no_source);
    }
    #[cfg(feature = "git")]
    {
        match crate::source_repo::discover_source_repo(store, project) {
            Ok(source) => resolve_review(store, project, review, Some(&source)),
            Err(e) => rdm_core::ops::reviews::ReviewResolution {
                source_note: Some(e.to_string()),
                ..resolve_review(store, project, review, no_source)
            },
        }
    }
    #[cfg(not(feature = "git"))]
    {
        rdm_core::ops::reviews::ReviewResolution {
            source_note: Some(
                "this build has no git support — anchor resolution skipped".to_string(),
            ),
            ..resolve_review(store, project, review, no_source)
        }
    }
}

/// Discovers the source checkout and hands the parsed `change/<rev>` target
/// to [`rdm_core::change::resolve_change_target`], which owns every rule
/// about head/base/branch resolution.
///
/// The CLI's share is exactly the environment-bound part: *which* checkout
/// to read (cwd vs. the project's configured `source.repo`) and which branch
/// the project calls its default.
fn resolve_change_target(
    store: &AppStore,
    project: &str,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
    parsed: &ReviewTarget,
    base: Option<&str>,
) -> Result<(ReviewTarget, Option<String>)> {
    #[cfg(not(feature = "git"))]
    {
        let _ = (store, project, raw_repo_config, global_config, parsed, base);
        bail!("this build has no git support — `change/` reviews require the `git` feature");
    }
    #[cfg(feature = "git")]
    {
        let ReviewTarget::Change { head: rev, .. } = parsed else {
            bail!("internal: resolve_change_target called on a non-change target");
        };
        let source = crate::source_repo::discover_source_repo(store, project)?;
        // The frontmatter `source.default_branch` still wins; the
        // project-resolved config value is the fallback beneath it.
        let config_default = project_default_branch(project, raw_repo_config, global_config)?;
        let default_branch =
            rdm_core::ops::reviews::source_default_branch(store, project, Some(&config_default));
        Ok(rdm_core::change::resolve_change_target(
            &source,
            rev,
            base,
            &default_branch,
        )?)
    }
}

/// Resolves the target of a follow-up `change/<rev>` review: loads the
/// followed review's head through core, discovers the source checkout, and
/// hands both to [`rdm_core::change::resolve_follow_up_target`], which owns
/// the ancestry and empty-range rules.
fn resolve_follow_up_target(
    store: &AppStore,
    project: &str,
    parsed: &ReviewTarget,
    followed_id: &str,
) -> Result<(ReviewTarget, Option<String>)> {
    #[cfg(not(feature = "git"))]
    {
        let _ = (store, project, parsed, followed_id);
        bail!("this build has no git support — `change/` reviews require the `git` feature");
    }
    #[cfg(feature = "git")]
    {
        let ReviewTarget::Change { head: rev, .. } = parsed else {
            bail!("internal: resolve_follow_up_target called on a non-change target");
        };
        // Before source discovery, so an unknown id is reported as such
        // wherever the command runs.
        let followed_head =
            rdm_core::ops::reviews::followed_review_head(store, project, followed_id)?;
        let source = crate::source_repo::discover_source_repo(store, project)?;
        Ok(rdm_core::change::resolve_follow_up_target(
            &source,
            rev,
            followed_id,
            &followed_head,
        )?)
    }
}

/// Resolves `default_branch` for `project` from the process environment and
/// the raw repo and global configs.
fn project_default_branch(
    project: &str,
    raw_repo_config: &Config,
    global_config: &GlobalConfig,
) -> Result<String> {
    Ok(rdm_core::config::resolve_default_branch(
        Some(project),
        raw_repo_config,
        global_config,
        |k| std::env::var(k).ok(),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?
    .value)
}

/// Resolves `--implements` for a `change/` review: the explicit reference
/// when given, otherwise inferred from the worktree the command is running
/// in.
///
/// Both rules live in core ([`rdm_core::ops::plan::parse_implements_reference`]
/// and [`rdm_core::ops::plan::infer_implemented_plan`]); what stays here is
/// the environmental step neither can do — asking the current directory
/// which plan item it is a worktree for.
fn resolve_implements(
    store: &AppStore,
    project: &str,
    explicit: Option<&str>,
) -> Result<Option<rdm_core::item_ref::ItemRef>> {
    if let Some(raw) = explicit {
        return Ok(Some(rdm_core::ops::plan::parse_implements_reference(raw)?));
    }
    #[cfg(not(feature = "git"))]
    {
        let _ = (store, project);
        bail!(
            "--implements is required in a build without git support — pass --implements rdm:plan/<slug>"
        );
    }
    #[cfg(feature = "git")]
    {
        let cwd = std::env::current_dir().context("failed to read the current directory")?;
        let current = rdm_git::worktree::current(&cwd).ok().flatten();
        let Some(current) = current else {
            bail!(
                "not inside a recognized phase or task worktree, so the implemented plan cannot be inferred — pass --implements rdm:plan/<slug>"
            );
        };
        let parsed = rdm_git::worktree::ItemRef::parse(&current.item).map_err(|e| {
            anyhow::anyhow!(
                "could not read this worktree's plan item ({e}) — pass --implements rdm:plan/<slug>"
            )
        })?;
        if let rdm_git::worktree::ItemRef::Roadmap { roadmap } = &parsed {
            bail!(
                "this worktree covers the whole roadmap '{roadmap}', which has no single plan to infer — pass --implements rdm:plan/<slug>"
            );
        }
        // `Phase`/`Task` only past the `Roadmap` guard above, so this is
        // exactly the conversion `rdm-cli`'s `verify run --item` also needs
        // — shared via `crate::worktree_item::to_core` rather than re-matched
        // here.
        let item = crate::worktree_item::to_core(&parsed);
        Ok(Some(rdm_core::ops::plan::infer_implemented_plan(
            store, project, &item,
        )?))
    }
}

/// The source repository a comment's anchor is derived against, when
/// `needed` (a `change/` review that requests an anchor); `None` otherwise.
///
/// Anchor derivation itself — and the fall-back that maps a refusal to a
/// stored reason — lives in
/// [`rdm_core::ops::reviews::add_comment_with_anchor`]. The CLI's share is
/// the environmental part: which checkout to read.
#[cfg(feature = "git")]
fn discover_anchor_source(
    store: &AppStore,
    project: &str,
    needed: bool,
) -> Result<Option<rdm_git::GitSourceRepo>> {
    if !needed {
        return Ok(None);
    }
    Ok(Some(crate::source_repo::discover_source_repo(
        store, project,
    )?))
}

/// The no-git counterpart: there is no repository to discover, so a change
/// anchor is refused up front.
#[cfg(not(feature = "git"))]
fn discover_anchor_source(
    _store: &AppStore,
    _project: &str,
    needed: bool,
) -> Result<Option<rdm_core::source::MemorySourceRepo>> {
    if needed {
        bail!("this build has no git support — `change/` reviews require the `git` feature");
    }
    Ok(None)
}

/// Renders a filtered review list in the requested format.
fn render_review_list(
    store: &AppStore,
    project: &str,
    reviews: &[(String, Document<Review>)],
    format: OutputFormat,
) -> Result<()> {
    match format {
        OutputFormat::Json => {
            let arr: Vec<_> = reviews
                .iter()
                .map(|(id, doc)| review_json(id, doc, resolve_all(store, project, doc)))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&arr).context("failed to serialize reviews")?
            );
        }
        OutputFormat::Table => print!("{}", table::format_review_table(reviews)),
        OutputFormat::Markdown => print!("{}", display::format_review_list_md(reviews)),
        OutputFormat::Human => print!("{}", display::format_review_list(reviews)),
    }
    maybe_print_uncommitted_hint(store);
    Ok(())
}

/// Maps [`rdm_core::error::Error::ReviewEmpty`] into a message that names
/// `--body` when the user *did* pass one but it was whitespace-only (and
/// therefore treated as no summary) — otherwise the core message would
/// gaslight them with "no summary".
fn map_blank_summary(err: anyhow::Error, blank_body_given: bool) -> anyhow::Error {
    if blank_body_given
        && let Some(rdm_core::error::Error::ReviewEmpty(id)) =
            err.downcast_ref::<rdm_core::error::Error>()
    {
        return anyhow::anyhow!(
            "review '{id}' has no comments, and the --body you passed is blank — pass non-empty summary text to --body (or add a comment first)"
        );
    }
    err
}

/// Maps [`rdm_core::error::Error::ReviewNotDraft`] from a delete into a
/// message that names `--force` (the generic draft-state message doesn't).
fn map_delete_not_draft(err: anyhow::Error) -> anyhow::Error {
    if let Some(rdm_core::error::Error::ReviewNotDraft(id)) =
        err.downcast_ref::<rdm_core::error::Error>()
    {
        return anyhow::anyhow!(
            "review '{id}' has been submitted and is part of the record — pass --force to delete it anyway"
        );
    }
    err
}

/// Lowercase label for a pending-review item's kind.
fn kind_str(kind: PendingReviewKind) -> &'static str {
    match kind {
        PendingReviewKind::Phase => "phase",
        PendingReviewKind::Task => "task",
    }
}
