//! The `reviews` extension: the review operations over this crate's review
//! logic, which are the `rdm review` commands but `review source` (the
//! worktrees extension's).
//!
//! Each command is generated from its operation's spec and printed through
//! its view ([`crate::display::view`]). `review.show`, `review.list` and
//! `review.requests` return the reviews as `review show --format json`
//! prints them (without locating their comments when the adapter prints the
//! list in a format that shows no positions), `review.settled` the comments resolved `wont-fix` on a phase
//! or task's change reviews and `review.gating` those that held its change
//! back, `review.start`, `review.submit` and
//! `review.update` the review they wrote, `review.delete` names what it
//! deleted, and `review.comment` returns the comment it added, warning when
//! the anchor it was asked for was refused and the comment stored
//! whole-document. `review.annotations` and `review.records` are no
//! command: other extensions call them. Nor are the operations an adapter's
//! pages and forms call: `review.add-comment` (a stored anchor or a line
//! range, the review returned), `review.edit-comment`,
//! `review.remove-comment`, `review.anchor-selection` (a verified
//! selection's anchor), `review.counts` and `review.on-document` (the
//! reviews a document's page shows).
//!
//! Documents are read and written through a [`HostStore`]. A `change/`
//! review's anchors are read through the source the caller attached
//! ([`HostChangeSource`]), and what a caller names in it through a
//! [`CallerSource`]. Starting a `change/` review, following one,
//! deriving a comment's anchor in source, and resolving an applied commit
//! read the caller's repositories, which reach an operation through the
//! workspace ports; until those are attached, such input is refused as
//! `invalid-input` before anything is staged.
//!
//! The review's author is the `author` input, else the call context's
//! actor; `review.list`'s `mine` is the actor too.

use crate::anchor::{LineRange, QuoteSelector};
use crate::json;
use crate::model::{Anchor, CommentDoc, ReviewCommentStatus, ReviewState, Verdict};
use crate::ops::{
    AddComment, AnchorRequest, AnchorUpdate, CreateReview, DocUpdate, OnAnchorFailure,
    ReviewFilter, ReviewTransition, UpdateComment,
};
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{AnchorState, ReviewGuidance, ReviewTarget, is_full_commit_sha};
use rdm_core::ops::BodyUpdate;
use rdm_extkit::Kit;
use rdm_extkit::schema::{
    array_of, boolean, described, enum_of, integer, object, object_with, project, slug, string,
    strings, with_contributed,
};
use rdm_extkit::source::{CallerSource, attached, is_remote, refuse_unreachable};
use rdm_host::adapter::printed_format;
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterFlag, AdapterHints, BodyInput, CommandHint, Extension, ExtensionError, FlagHint, Host,
    HostChangeSource, HostStore, Manifest, OperationSpec, RenderFormat, RepoRole, View,
    ViewRequest,
};
use rdm_kernel::kind::DocRef;
use rdm_kernel::source::SourceRepo;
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

/// The comment statuses `review update --status` sets.
const COMMENT_STATUSES: &[&str] = &["open", "addressed", "wont-fix"];

/// Every anchor state a comment may record, as
/// [`AnchorState::KNOWN`] spells them.
fn anchor_states() -> Vec<&'static str> {
    AnchorState::KNOWN.iter().map(AnchorState::as_str).collect()
}

struct Op {
    name: &'static str,
    summary: &'static str,
    required: &'static [&'static str],
    properties: Value,
    output: Value,
    mutates: bool,
    hints: AdapterHints,
}

/// `op`'s spec. An operation that is a command describes its output in the
/// shared rendering vocabulary ([`ReviewsExtension::view`]).
fn spec(op: Op) -> OperationSpec {
    OperationSpec {
        name: op.name.to_string(),
        summary: op.summary.to_string(),
        input: object(op.required, op.properties),
        output: op.output,
        mutates: op.mutates,
        view: op.hints.command.is_some(),
        hints: op.hints,
        renders: Vec::new(),
    }
}

/// The hints of an `rdm review <verb>` command: placed as `review <verb>`,
/// its `project` resolved as every command resolves one, `positional` in
/// order, and `about` its long help.
fn command(positional: &[&str], about: Option<&str>) -> AdapterHints {
    let mut hint = CommandHint::default();
    if let Some(about) = about {
        hint = hint.about(about);
    }
    AdapterHints::default()
        .positional(positional)
        .project("project")
        .command(hint)
}

/// A flag whose value may start with `-`.
fn hyphen() -> FlagHint {
    FlagHint::default().hyphen_values()
}

/// A flag whose value is shown as `name` in help.
fn named(name: &str) -> FlagHint {
    FlagHint::default().value_name(name)
}

/// The help of a review command's `review_id`.
fn review_id(what: &str) -> Value {
    described(slug(), what)
}

/// The help of a review command's `project`.
fn project_of(what: &str) -> Value {
    described(project(), what)
}

const PENDING_ABOUT: &str = "Scope is decided by *branch identity* first: an item is in scope \
when its stamped `review_branch` equals the current checkout's branch (keeping roadmaps exactly \
isolated). When the item carries no branch stamp (legacy / pre-stamp) or the current checkout \
has no resolvable branch (detached HEAD, a non-repo cwd, or git unavailable), it falls back to \
SHA reachability — keeping items whose stamped `review_sha` is reachable from HEAD, and failing \
open on any git error so work is never silently hidden. This is the shared source of truth for \
the review Stop hook and the `rdm-review` skill.";

const RESTAMP_ABOUT: &str = "Run this after amending or rebasing a commit while an item is \
still `needs-review`: the original stamp would otherwise point at a now-dangling commit and the \
item could silently drop out of `review pending` scope (via the SHA-reachability fallback). \
Scope matches `review pending` exactly, so it only ever touches items this checkout already \
owns. It is idempotent — items already stamped at the current HEAD/branch are left untouched \
(no plan-repo write). The review Stop hook calls this automatically before checking scope, so \
it normally runs transparently.";

const BLOCKED_ABOUT: &str = "A blocked phase is one a dispatched run could not resolve on its \
own: an ambiguous acceptance criterion, an architectural decision with no clear default, an \
exhausted retry budget, or a hard external dependency. This surfaces them all in one place so \
they can be answered in a batch.";

const START_ABOUT: &str = "Stamps the plan-repo HEAD as the review's `created_commit`, so quote \
anchors added later are derived against the version of the target the reviewer is looking \
at.\n\nWith `--on change/<sha>` (or `--on change/HEAD` from inside a source checkout) the review \
targets the *code* instead: the revision is rev-parsed to a full SHA and pinned, and its base is \
recorded (`--base`, else the merge-base with the project's default branch). With `--follows \
<review-id>` the change review is a follow-up of an earlier one and covers only the commits \
since that review's head; `--rechecked` then names the gating comments of the reviews behind it \
that were checked again.";

const COMMENT_ABOUT: &str = "With `--quote`, the quoted text is located in the comment's \
document as of the review's `created_commit` and a text-quote anchor (quote + ~32 chars of \
surrounding context) is derived automatically. Without `--quote`, the comment applies to the \
whole document. A quote that occurs more than once needs `--occurrence <n>` or `--near-line \
<line>` (the occurrence starting nearest that line).\n\nOn a `change/` review, `--quote` \
additionally requires `--path`: the quote is located in that file's content at the reviewed \
head and must fall inside a hunk the change touches.\n\nWith `--line <start>[-<end>]` (instead \
of `--quote`), the comment is anchored to those 1-based body lines of the comment's document as \
of the review's `created_commit`, and rdm captures their text as the anchor's snippet. Copy line \
numbers from `show --numbered --at <created_commit>`. Not valid on a `change/` review.\n\nA \
comment without `--quote` or `--line` records why it has no anchor: pass `--anchor-state` (and, \
on a change review, `--intended-path`) to record a reason, or omit both for a deliberate \
whole-document comment. With `--on-anchor-failure whole-document`, a refused anchor is stored \
whole-document with core's reason instead of failing, with a warning naming the refusal.\n\nOn \
a `change/` review, `--document <ref>` records that the comment is about a plan-repo document — \
the reviewed item or its implementation plan — rather than a source file. It is a \
whole-document comment on that document, not a lost anchor.\n\nOn a `change/` review, \
`--gating` marks a comment that holds the change back: the `reviewed` gate accepts a follow-up \
of a review that requested changes only when every such comment was checked again.";

const SUBMIT_ABOUT: &str = "After submission the comment structure is locked; only comment \
resolutions (status, applied commit, reply) may change.";

const UPDATE_ABOUT: &str = "Transitions are validated by the review lifecycle: `dismissed` \
closes a draft or submitted review without acting on it; `addressed` requires a submitted \
review whose comments are all resolved.";

const SETTLED_ABOUT: &str = "Each comment is headed by its link \
(`rdm:review/<id>#c<n>`), oldest review first, with the reply that settled it. \
A comment closed without a reply is not listed: nothing says why it was closed. A change review \
belongs to the item whose implementation plan it records, and every plan of the item counts, \
superseded ones included. An item with nothing settled, or one that does not exist, prints none.";

const GATING_ABOUT: &str = "Each comment is headed by its link \
(`rdm:review/<id>#c<n>`), oldest review first, whatever became of it. The links are what `review \
start --rechecked` takes. A change review belongs to the item whose implementation plan it \
records, and every plan of the item counts, superseded ones included. An item without such a \
comment, or one that does not exist, prints none.";

/// The help of `--on` where it names the item under review.
const ON_HELP: &str = "The item under review: `roadmap/<slug>`, \
`phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`, `plan/<slug>`, or `change/<sha-or-rev>` \
(including `change/HEAD`)";

#[allow(clippy::too_many_lines)]
fn operations() -> Vec<OperationSpec> {
    let anchor_states = anchor_states();
    [
        Op {
            name: "review.blocked",
            summary: "List the blocked phases, with the reason each is blocked",
            required: &["project"],
            properties: json!({ "project": project_of("Project to inspect") }),
            output: array_of(object_with(&["identifier", "project", "title"])),
            mutates: false,
            hints: command(&[], Some(BLOCKED_ABOUT)),
        },
        Op {
            name: "review.list",
            summary: "List reviews, by target, state, verdict, author or open comments",
            required: &["project"],
            properties: json!({
                "project": project_of("Project to list reviews for"),
                "on": described(
                    slug(),
                    "Keep only reviews of this target: `roadmap/<slug>`, \
                     `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`, `plan/<slug>`, or \
                     `change/<sha>` (matched on the head SHA; the recorded base is provenance \
                     and is not compared)"
                ),
                "state": described(
                    enum_of(STATES),
                    "Keep only reviews in this state (draft, submitted, addressed, dismissed)"
                ),
                "verdict": described(
                    enum_of(VERDICTS),
                    "Keep only reviews with this verdict (approve, request-changes, comment)"
                ),
                "author": described(
                    string(),
                    "Keep only reviews by this author (see also --mine)"
                ),
                "mine": described(
                    boolean(),
                    "Keep only reviews by the resolved review author — the same resolution \
                     `review start` uses (`RDM_REVIEW_AUTHOR`, then `$USER`/`$USERNAME`)"
                ),
                "open_comments": described(
                    boolean(),
                    "Keep only reviews holding at least one open comment (a comment that is \
                     neither addressed nor wont-fix). Combines with every other filter"
                )
            }),
            output: array_of(review_schema()),
            mutates: false,
            hints: command(&[], Some("Newest first (by `created`, ties broken by id)."))
                .conflict("mine", "author"),
        },
        Op {
            name: "review.requests",
            summary: "The submitted reviews requesting changes",
            required: &["project"],
            properties: json!({ "project": project_of("Project to list requests for") }),
            output: array_of(review_schema()),
            mutates: false,
            hints: command(
                &[],
                Some(
                    "The agent work queue (shorthand for `list --state submitted --verdict \
                     request-changes`).",
                ),
            ),
        },
        Op {
            name: "review.settled",
            summary: "The findings settled on a phase or task: the comments resolved \
                      `wont-fix` with a reply on its change reviews",
            required: &["project", "on"],
            properties: json!({
                "project": project_of("Project the item belongs to"),
                "on": described(
                    slug(),
                    "The phase or task: `phase/<roadmap-slug>/<stem-or-number>` or `task/<slug>`"
                ),
                "no_body": described(
                    boolean(),
                    "Suppress each comment's body and reply (its link and change only)"
                )
            }),
            output: array_of(object_with(&["comment", "change"])),
            mutates: false,
            hints: command(&[], Some(SETTLED_ABOUT)),
        },
        Op {
            name: "review.gating",
            summary: "The comments that held back a phase or task: those marked `gating` on \
                      its change reviews",
            required: &["project", "on"],
            properties: json!({
                "project": project_of("Project the item belongs to"),
                "on": described(
                    slug(),
                    "The phase or task: `phase/<roadmap-slug>/<stem-or-number>` or `task/<slug>`"
                ),
                "no_body": described(
                    boolean(),
                    "Suppress each comment's body and reply (its link, change and status only)"
                )
            }),
            output: array_of(object_with(&["comment", "change", "status"])),
            mutates: false,
            hints: command(&[], Some(GATING_ABOUT)),
        },
        Op {
            name: "review.show",
            summary: "Show a review with each comment's anchor resolved",
            required: &["project", "review_id"],
            properties: json!({
                "project": project_of("Project the review belongs to"),
                "review_id": review_id("Id of the review to show"),
                "no_body": described(
                    boolean(),
                    "Suppress the summary and comment bodies (metadata only)"
                )
            }),
            output: with_contributed(review_schema()),
            mutates: false,
            hints: command(
                &["review_id"],
                Some(
                    "The summary plus each comment with its anchor quote and resolution state \
                     (resolved / drifted / unresolved).",
                ),
            ),
        },
        Op {
            name: "review.start",
            summary: "Start a draft review of a roadmap, phase, task, plan or code change",
            required: &["project", "on"],
            properties: json!({
                "project": project_of("Project the target belongs to"),
                "on": described(slug(), ON_HELP),
                "base": described(
                    slug(),
                    "For a `change/` review: the revision the change is diffed against. \
                     Defaults to the merge-base of the head with the project's default branch"
                ),
                "implements": described(
                    slug(),
                    "For a `change/` review: the implementation plan this change implements \
                     (`rdm:plan/<slug>` or `plan/<slug>`), or `roadmap/<slug>` for the one \
                     review of the commits a rebase changed in a roadmap. When omitted inside a \
                     recognized worktree, inferred from the item's single `approved` plan"
                ),
                "follows": described(
                    slug(),
                    "For a `change/` review: the id of the earlier change review this one \
                     follows. The new review covers the commits from that review's head to \
                     `<head>`, so its base is that head (`--base` cannot be combined with it) \
                     and it implements the same plan. Refused when that head is not an \
                     ancestor of `<head>`"
                ),
                "rechecked": described(
                    strings(),
                    "With `--follows`: the gating comments of earlier reviews that this one \
                     checked again, as `rdm:review/<id>#c<n>`. Repeatable and comma-separated"
                ),
                "author": described(
                    string(),
                    "Review author (defaults to $RDM_REVIEW_AUTHOR, then $USER)"
                ),
                "guidance": described(
                    string(),
                    "The guidance the review was judged by: what \
                     `rdm guidance list --format json` printed"
                ),
                "body": described(string(), "Initial summary body for the review")
            }),
            output: review_schema(),
            mutates: true,
            hints: command(&[], None)
                .body("body", BodyInput::FlagOrEditor)
                .flag("body", hyphen())
                .flag("follows", named("REVIEW_ID"))
                .flag("rechecked", named("LINK"))
                .flag("guidance", named("JSON"))
                .conflict("follows", "base")
                .command(CommandHint::default().about(START_ABOUT).group_about(
                    "Author document reviews and inspect items awaiting \
                             implementation review",
                )),
        },
        Op {
            name: "review.comment",
            summary: "Add a comment to a draft review, anchored or whole-document",
            required: &["project", "review_id", "body"],
            properties: json!({
                "project": project_of("Project the review belongs to"),
                "review_id": review_id("Id of the draft review to comment on"),
                "quote": described(
                    string(),
                    "Exact text in the target's body the comment is anchored to"
                ),
                "path": described(
                    slug(),
                    "On a `change/` review: the source-repo-relative path of the file the \
                     quote lives in. A path containing `@` or `#` is refused — the \
                     `rdm:src/<path>@<rev>#L<n>` permalink grammar reserves both, so the \
                     derived link would not resolve back to the file"
                ),
                "occurrence": described(
                    integer(1),
                    "Which occurrence of `--quote` to anchor to (1-based), when the quoted \
                     text appears more than once. Occurrences are counted without overlap (the \
                     quote \"aa\" occurs twice in \"aaaa\", not three times)"
                ),
                "near_line": described(
                    integer(1),
                    "When `--quote` occurs more than once, anchor to the occurrence whose first \
                     line is nearest this 1-based line (the earlier one on a tie): a line of the \
                     document as numbered by `show --numbered` at the review's \
                     `created_commit`, or on a `change/` review a line of `--path` at the \
                     reviewed head. A quote that occurs once anchors as without it. Mutually \
                     exclusive with `--occurrence`"
                ),
                "line": described(
                    slug(),
                    "Anchor to a range of 1-based body lines, `N` or `N-M`, as numbered by \
                     `show --numbered` at the review's `created_commit` (not valid on a \
                     `change/` review). Mutually exclusive with `--quote`"
                ),
                "doc": described(
                    slug(),
                    "Scope the comment to one of the roadmap's phases \
                     (`phase/<stem-or-number>`). Only valid on roadmap reviews"
                ),
                "anchor_state": described(
                    enum_of(&anchor_states),
                    "Why this anchorless comment has no anchor (e.g. `outside-hunk`, \
                     `path-missing`). Omitted, a comment without `--quote` is recorded as \
                     `whole-document`"
                ),
                "intended_path": described(
                    slug(),
                    "On a `change/` review: the source-repo-relative file an anchorless \
                     comment is about. For a comment without `--quote`; `--on-anchor-failure \
                     whole-document` records the requested `--path` itself"
                ),
                "document": described(
                    slug(),
                    "On a `change/` review: the plan-repo document this comment is about \
                     (`phase/<roadmap>/<stem-or-number>`, `task/<slug>`, `plan/<slug>` or \
                     `roadmap/<slug>`), for a finding about a plan-repo document rather than a \
                     source file"
                ),
                "on_anchor_failure": described(
                    enum_of(&["refuse", "whole-document"]),
                    "What to do when the requested anchor is refused: `refuse` (the default) \
                     fails the command; `whole-document` stores the comment without an anchor, \
                     recording core's reason (and the requested `--path` as its intended path), \
                     exits 0, and warns of the refusal"
                ),
                "gating": described(
                    boolean(),
                    "On a `change/` review: this comment holds the change back until a later \
                     review checks it again"
                ),
                "body": described(string(), "Comment text")
            }),
            output: object_with(&["review_id", "comment_id", "anchored"]),
            mutates: true,
            hints: command(&["review_id"], Some(COMMENT_ABOUT))
                .body("body", BodyInput::FlagOrEditor)
                .flag("body", hyphen())
                .flag("quote", hyphen())
                .flag("near_line", named("LINE"))
                .flag("line", named("START[-END]"))
                .flag("anchor_state", named("STATE"))
                .flag("intended_path", named("PATH"))
                .flag("document", named("REF"))
                .flag("on_anchor_failure", named("MODE"))
                .requires("path", "quote")
                .requires("occurrence", "quote")
                .requires("near_line", "quote")
                .requires_one_of("on_anchor_failure", &["quote", "line"])
                .conflict("near_line", "occurrence")
                .conflict("line", "quote")
                .conflict("line", "anchor_state")
                .conflict("line", "intended_path")
                .conflict("anchor_state", "quote")
                .conflict("intended_path", "quote")
                .conflict("document", "quote")
                .conflict("document", "path")
                .conflict("document", "line")
                .conflict("document", "intended_path")
                .conflict("document", "on_anchor_failure")
                .conflict("on_anchor_failure", "anchor_state"),
        },
        Op {
            name: "review.submit",
            summary: "Submit a draft review with a verdict",
            required: &["project", "review_id", "verdict"],
            properties: json!({
                "project": project_of("Project the review belongs to"),
                "review_id": review_id("Id of the draft review to submit"),
                "verdict": described(
                    enum_of(VERDICTS),
                    "Overall verdict (approve, request-changes, or comment)"
                ),
                "body": described(
                    string(),
                    "Replace the review's summary body before submitting"
                )
            }),
            output: review_schema(),
            mutates: true,
            hints: command(&["review_id"], Some(SUBMIT_ABOUT))
                .body("body", BodyInput::FlagOrEditor)
                .flag("body", hyphen()),
        },
        Op {
            name: "review.update",
            summary: "Resolve a review's comment, or close the review",
            required: &["project", "review_id"],
            properties: json!({
                "project": project_of("Project the review belongs to"),
                "review_id": review_id("Id of the review to update"),
                "state": described(
                    enum_of(&["addressed", "dismissed"]),
                    "Transition the review to a terminal state"
                ),
                "comment": described(
                    integer(1),
                    "Comment id to update (see `rdm review show` for ids)"
                ),
                "status": described(
                    enum_of(COMMENT_STATUSES),
                    "New resolution status for the comment (addressed or wont-fix)"
                ),
                "applied_commit": described(slug(), "Commit SHA that addressed the comment"),
                "reply": described(string(), "Reply note recorded on the comment")
            }),
            output: review_schema(),
            mutates: true,
            hints: command(&["review_id"], Some(UPDATE_ABOUT))
                .flag("reply", hyphen())
                .requires("status", "comment")
                .requires("applied_commit", "comment")
                .requires("reply", "comment")
                .adapter_flag(AdapterFlag::ignored(
                    "no-edit",
                    Some(
                        "Accepted for uniformity with the other mutators; `review update` never \
                         opens an editor, so this is a no-op",
                    ),
                )),
        },
        Op {
            name: "review.pending",
            summary: "List the needs-review items in scope of the current source-repo checkout",
            required: &["project"],
            properties: json!({ "project": project_of("Project to inspect") }),
            output: array_of(object_with(&["kind", "identifier", "project", "title"])),
            mutates: false,
            hints: command(&[], Some(PENDING_ABOUT)),
        },
        Op {
            name: "review.restamp",
            summary: "Restamp every in-scope needs-review item with the current source-repo \
                      HEAD and branch",
            required: &["project"],
            properties: json!({ "project": project_of("Project to inspect") }),
            output: array_of(object_with(&["kind", "identifier", "project"])),
            mutates: true,
            hints: command(&[], Some(RESTAMP_ABOUT)),
        },
        Op {
            name: "review.delete",
            summary: "Delete a review (drafts only, unless forced)",
            required: &["project", "review_id"],
            properties: json!({
                "project": project_of("Project the review belongs to"),
                "review_id": review_id("Id of the review to delete"),
                "force": described(boolean(), "Delete even a submitted or terminal review")
            }),
            output: object_with(&["deleted"]),
            mutates: true,
            hints: command(&["review_id"], None),
        },
        Op {
            name: "review.annotations",
            summary: "The review comments anchored on a code location",
            required: &["project", "query"],
            properties: json!({ "project": project(), "query": { "type": "object" } }),
            output: object_with(&["parts"]),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.records",
            summary: "Every review of a project as recorded, by id, with no anchor resolved",
            required: &["project"],
            properties: json!({ "project": project(), "no_body": boolean() }),
            output: array_of(object_with(&[
                "id", "author", "target", "state", "body", "comments",
            ])),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.add-comment",
            summary: "Add a comment to a draft review, with a stored anchor or a line range, and \
                      return the review",
            required: &["project", "review_id", "body"],
            properties: json!({
                "project": project_of("Project the review belongs to"),
                "review_id": review_id("Id of the draft review to comment on"),
                "body": described(string(), "Comment text (Markdown); must not be blank"),
                "doc": described(
                    slug(),
                    "Scope the comment to one of the roadmap's phases \
                     (`phase/<stem-or-number>`). Only valid on roadmap reviews"
                ),
                "anchor": described(
                    json!({ "type": "object" }),
                    "An anchor to store as given (tagged on `anchor_type`); an anchor of an \
                     unknown type is stored untouched. A `line-range` anchor is refused: \
                     request one with `line`. Not with `line`, `anchor_state`, \
                     `intended_path` or `document`"
                ),
                "line": described(
                    slug(),
                    "Anchor to a range of 1-based body lines, `N` or `N-M`, of the document as \
                     of the review's `created_commit` (not valid on a `change/` review)"
                ),
                "anchor_state": described(
                    enum_of(&anchor_states),
                    "Why this anchorless comment has no anchor; omitted, it is recorded as \
                     `whole-document`"
                ),
                "intended_path": described(
                    slug(),
                    "On a `change/` review: the source-repo-relative file an anchorless \
                     comment is about"
                ),
                "document": described(
                    slug(),
                    "On a `change/` review: the plan-repo document this comment is about"
                )
            }),
            output: review_schema(),
            mutates: true,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.edit-comment",
            summary: "Edit one comment of a review: its structure while the review is a draft, \
                      its resolution once submitted",
            required: &["project", "review_id", "comment"],
            properties: json!({
                "project": project(),
                "review_id": slug(),
                "comment": described(integer(1), "Id of the comment to edit"),
                "body": described(string(), "New comment text; must not be blank. Draft only"),
                "anchor": described(
                    json!({ "type": ["object", "null"] }),
                    "Absent keeps the anchor, `null` clears it (a whole-document comment), an \
                     anchor replaces it. Draft only"
                ),
                "doc": described(
                    json!({ "type": ["string", "null"] }),
                    "Absent keeps the scope, `null` clears it, `phase/<stem-or-number>` \
                     replaces it (roadmap reviews only). Draft only"
                ),
                "status": described(
                    enum_of(COMMENT_STATUSES),
                    "New resolution status. Submitted reviews only"
                ),
                "applied_commit": described(
                    slug(),
                    "The commit that addressed the comment, resolved as `review update` \
                     resolves it. Once submitted"
                ),
                "reply": described(string(), "Reply note. Once submitted")
            }),
            output: review_schema(),
            mutates: true,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.remove-comment",
            summary: "Remove a comment from a draft review",
            required: &["project", "review_id", "comment"],
            properties: json!({
                "project": project(),
                "review_id": slug(),
                "comment": described(integer(1), "Id of the comment to remove")
            }),
            output: review_schema(),
            mutates: true,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.anchor-selection",
            summary: "The text-quote anchor a selection of a review's document derives, when it \
                      is verified",
            required: &["project", "review_id", "start", "end", "text"],
            properties: json!({
                "project": project(),
                "review_id": slug(),
                "doc": described(
                    slug(),
                    "The document the offsets index: `phase/<stem-or-number>` on a roadmap \
                     review; omitted, the review's own target"
                ),
                "start": described(
                    integer(0),
                    "Start of the selection, a byte offset into the document's current body"
                ),
                "end": described(integer(0), "End of the selection (exclusive)"),
                "text": described(string(), "The visible text the user selected")
            }),
            output: object_with(&["anchor"]),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.counts",
            summary: "Open reviews and open comments per roadmap and per task",
            required: &["project"],
            properties: json!({ "project": project() }),
            output: object_with(&["roadmaps", "tasks"]),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
        },
        Op {
            name: "review.on-document",
            summary: "The reviews a document's page shows, oldest first",
            required: &["project", "on"],
            properties: json!({
                "project": project(),
                "on": described(
                    slug(),
                    "The document: `roadmap/<slug>`, `phase/<roadmap-slug>/<stem-or-number>`, \
                     `task/<slug>` or `plan/<slug>`"
                ),
                "drafts": described(boolean(), "Include draft reviews")
            }),
            output: array_of(review_schema()),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
        },
    ]
    .into_iter()
    .map(spec)
    .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationsInput {
    project: String,
    query: rdm_core::kind_links::AnnotationQuery,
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
struct RecordsInput {
    project: String,
    #[serde(default)]
    no_body: bool,
}

/// What `review.settled` and `review.gating` take.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemCommentsInput {
    project: String,
    on: String,
    #[serde(default)]
    no_body: bool,
}

/// The phase or task `reference` names. A phase number is left as it is: the
/// item is only compared, as `plan.list` compares it, so one that does not
/// exist is no error.
fn reviewed_item(reference: &str) -> Result<ItemRef, ExtensionError> {
    match reference.parse() {
        Ok(ReviewTarget::Item(item @ (ItemRef::Phase { .. } | ItemRef::Task { .. }))) => Ok(item),
        _ => Err(KIT.invalid_input(format!(
            "on '{reference}' names no phase or task — pass \
             phase/<roadmap-slug>/<stem-or-number> or task/<slug>"
        ))),
    }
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
    #[serde(default)]
    rechecked: Vec<String>,
    author: Option<String>,
    guidance: Option<String>,
    body: Option<String>,
}

/// What is read of `rdm guidance list --format json`'s output: every other
/// key is ignored.
#[derive(Deserialize)]
struct GuidanceSelection {
    revision: String,
    documents: Vec<GuidanceDocument>,
}

/// One document of a [`GuidanceSelection`].
#[derive(Deserialize)]
struct GuidanceDocument {
    path: String,
}

/// The guidance `raw`, the JSON `rdm guidance list` printed, records.
fn parse_guidance(raw: &str) -> Result<ReviewGuidance, ExtensionError> {
    let selection: GuidanceSelection = serde_json::from_str(raw).map_err(|err| {
        KIT.invalid_input(format!(
            "guidance is not what `rdm guidance list --format json` prints: {err}"
        ))
    })?;
    if !is_full_commit_sha(&selection.revision) {
        return Err(KIT.invalid_input(format!(
            "guidance names the revision `{}`, which is not a full 40-character commit SHA — \
             pass what `rdm guidance list --format json` printed",
            selection.revision
        )));
    }
    Ok(ReviewGuidance {
        revision: selection.revision,
        documents: selection.documents.into_iter().map(|d| d.path).collect(),
    })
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
    #[serde(default)]
    gating: bool,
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
struct AddCommentInput {
    project: String,
    review_id: String,
    body: String,
    doc: Option<String>,
    anchor: Option<Anchor>,
    line: Option<String>,
    anchor_state: Option<String>,
    intended_path: Option<String>,
    document: Option<String>,
}

/// An input key that tells "absent" (the outer `None`: keep) from `null`
/// (`Some(None)`: clear) from a value (`Some(Some(v))`: set).
fn tri_state<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditCommentInput {
    project: String,
    review_id: String,
    comment: u32,
    body: Option<String>,
    #[serde(default, deserialize_with = "tri_state")]
    anchor: Option<Option<Anchor>>,
    #[serde(default, deserialize_with = "tri_state")]
    doc: Option<Option<String>>,
    status: Option<String>,
    applied_commit: Option<String>,
    reply: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveCommentInput {
    project: String,
    review_id: String,
    comment: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorSelectionInput {
    project: String,
    review_id: String,
    doc: Option<String>,
    start: usize,
    end: usize,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OnDocumentInput {
    project: String,
    on: String,
    #[serde(default)]
    drafts: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteInput {
    project: String,
    review_id: String,
    #[serde(default)]
    force: bool,
}

/// A review or core error as this extension reports it (see
/// [`Error::into_extension_error`](crate::Error::into_extension_error)).
fn core(err: impl Into<crate::Error>) -> ExtensionError {
    err.into().into_extension_error()
}

/// The workspace's source repository, for the caller to start a `change/`
/// review in or place a comment in, or why there is none (as the caller found
/// it).
fn change_source(host: &dyn Host) -> Result<CallerSource<'_>, ExtensionError> {
    attached(host).map_err(|reason| KIT.invalid_input(reason))
}

/// Refuses to look into the commits a `change/` review of `target` is of when
/// the call answers somebody else and one of them is not there or nothing leads
/// to it. A plan item's review reads no source.
// docs/specs/server/source-revisions.md#reviews-of-such-a-commit
// Every operation given a place in the reviewed source calls this before it
// looks there or stores the place: what is said of a quote or a path that the
// client chose tells it what the commit holds. The check of `review.start` is
// not enough, as a review of such a commit can be started at the command line.
fn refuse_unreachable_change(host: &dyn Host, target: &ReviewTarget) -> Result<(), ExtensionError> {
    let ReviewTarget::Change { head, base } = target else {
        return Ok(());
    };
    for rev in std::iter::once(head).chain(base) {
        refuse_unreachable(host, rev, "review_id").map_err(|err| KIT.revision(err))?;
    }
    Ok(())
}

/// `review.start`'s environment, as [`crate::ops::start_target`]
/// asks it: the source the caller attached, the default branch the
/// project's configuration names, and the plan item the caller recorded
/// its checkout as a worktree for.
struct StartEnv<'s, 'h> {
    store: &'s HostStore<'h>,
    project: &'s str,
}

impl<'s> crate::ops::StartEnv for StartEnv<'s, '_> {
    type Error = ExtensionError;
    type Source = CallerSource<'s>;

    fn core(&self, err: crate::Error) -> ExtensionError {
        core(err)
    }

    fn source(&self) -> Result<CallerSource<'s>, ExtensionError> {
        let store: &'s HostStore<'_> = self.store;
        change_source(store.host_ref())
    }

    fn default_branch(&self) -> Result<String, ExtensionError> {
        rdm_extkit::status::default_branch(KIT, self.store, self.project)
    }

    fn checkout_item(&self) -> Result<Option<ItemRef>, String> {
        match self.store.host_ref().repo_item(RepoRole::Checkout) {
            None => Ok(None),
            Some(Err(why)) => Err(why),
            Some(Ok(doc)) => ItemRef::from_doc_ref(&doc)
                .map(Some)
                .ok_or_else(|| format!("'{}:{}' is not a plan item", doc.kind(), doc.id())),
        }
    }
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
/// when it resolves in neither. When the call answers somebody else, a source
/// commit that nothing leads to resolves as little as a missing one, and the
/// refusal says so of both.
fn applied_commit_in(
    store: &HostStore<'_>,
    target: &ReviewTarget,
    sha: &str,
) -> Result<(String, crate::model::CommitRepo), ExtensionError> {
    use crate::ops::AppliedCommitCandidate;
    use rdm_kernel::store::VersionedStore;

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
    // docs/specs/server/source-revisions.md#refusals
    // A hidden source commit is a miss like any other here, so the plan repo is
    // tried after both and one refusal answers both.
    let caller_source = CallerSource::new(host);
    let source_resolve = |rev: &str| -> rdm_core::error::Result<Option<String>> {
        Ok(caller_source.rev_parse(rev)?)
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
    crate::ops::resolve_applied_commit(target, sha, plan, source)
        .map_err(core)?
        .map_err(|mut refusal| {
            if is_remote(host) {
                refusal.push_str(
                    " — over a server, a commit of the source repository counts only when a \
                     branch, a tag or its HEAD leads to it",
                );
            }
            KIT.invalid_input(refusal)
        })
}

/// What a `change/` review's anchors read: the workspace's source role, or
/// why there is none.
// docs/specs/server/source-revisions.md#reviews-of-such-a-commit
// Not the caller's view of it, so that a review of a rebased change still shows
// where its comments stand. What is read is where a quote on record stands in a
// commit on record: a client can add none to a commit it is not told of
// (`refuse_unreachable_change`), so it cannot try guesses.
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
        crate::ops::review_view(
            store.host_ref().kinds(),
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
///
/// `printed` is the format the adapter describes this output in, when it does
/// not use the whole of it ([`printed_format`]). None of those formats shows
/// where a comment is, so no comment is located for them.
fn review_list(
    store: &HostStore<'_>,
    project: &str,
    reviews: &[(String, rdm_core::document::Document<crate::model::Review>)],
    printed: Option<RenderFormat>,
) -> Result<Value, ExtensionError> {
    let source = anchor_source(store.host_ref());
    let read = |review: &crate::model::Review| match printed {
        Some(format) => crate::ops::unlocated_review(
            review,
            format!("anchors were not located: the {format} output shows no positions"),
        ),
        None => crate::ops::read_review(
            store.host_ref().kinds(),
            store,
            project,
            review,
            source.as_ref().map(Option::as_ref).map_err(Clone::clone),
        ),
    };
    KIT.output(
        reviews
            .iter()
            .map(|(id, doc)| json::review_reading_to_json(id, doc, read(&doc.frontmatter)))
            .collect::<Vec<_>>(),
    )
}

/// The comment scope `reference` (`phase/<stem-or-number>`) names on
/// `review`: only a roadmap review's comments are scoped.
fn comment_doc(
    store: &mut HostStore<'_>,
    project: &str,
    review: &crate::model::Review,
    reference: &str,
) -> Result<CommentDoc, ExtensionError> {
    match &review.target {
        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => {
            crate::ops::parse_comment_doc_ref(store, project, roadmap, reference).map_err(core)
        }
        _ => Err(core(crate::Error::CommentDocNotApplicable)),
    }
}

/// A comment body that is not blank, or the refusal of a blank one.
fn comment_body(body: String) -> Result<String, ExtensionError> {
    crate::ops::nonblank(Some(body))
        .ok_or_else(|| KIT.invalid_input("comment body must not be empty"))
}

/// The reviews `on`'s page shows: its own; on a phase, its roadmap's
/// reviews with a comment scoped into it; and on a phase or a task, the
/// change reviews implementing a plan that implements it. Drafts only with
/// `drafts`. Oldest first.
fn reviews_on_document(
    store: &mut HostStore<'_>,
    project: &str,
    on: &ReviewTarget,
    drafts: bool,
) -> Result<Vec<(String, rdm_core::document::Document<crate::model::Review>)>, ExtensionError> {
    use crate::model::CommentDocKind;
    let plans: Vec<String> = match on {
        ReviewTarget::Item(item @ (ItemRef::Phase { .. } | ItemRef::Task { .. })) => {
            match rdm_extkit::items::PlanItems::new(&mut *store)
                .plans_implementing(project, item, None)
            {
                Ok(plans) => plans.into_iter().map(|plan| plan.slug).collect(),
                Err(err) if rdm_extkit::items::is_unoffered(&err) => Vec::new(),
                Err(err) => return Err(err),
            }
        }
        _ => Vec::new(),
    };
    let applies = |review: &crate::model::Review| -> bool {
        if &review.target == on {
            return true;
        }
        match (on, &review.target) {
            (
                ReviewTarget::Item(ItemRef::Phase { roadmap, stem }),
                ReviewTarget::Item(ItemRef::Roadmap { roadmap: r }),
            ) => {
                r == roadmap
                    && review.comments.iter().any(|c| {
                        c.doc
                            .as_ref()
                            .is_some_and(|d| d.kind == CommentDocKind::Phase && &d.stem == stem)
                    })
            }
            (_, ReviewTarget::Change { .. }) => matches!(
                &review.implements,
                Some(ItemRef::Plan { slug }) if plans.contains(slug)
            ),
            _ => false,
        }
    };
    let mut reviews: Vec<_> = crate::io::list_reviews(&*store, project)
        .map_err(core)?
        .into_iter()
        .filter(|(_, doc)| {
            (drafts || doc.frontmatter.state != ReviewState::Draft) && applies(&doc.frontmatter)
        })
        .collect();
    reviews.sort_by_key(|(_, doc)| doc.frontmatter.created);
    Ok(reviews)
}

impl Extension for ReviewsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations())?;
        // Asking whether anything leads to a source revision is new in 0.1.15.
        manifest.api = VersionReq::parse("^0.1.15")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        Ok(manifest)
    }

    fn kinds(&self) -> Vec<rdm_kernel::kind::KindSpec> {
        vec![crate::kind::REVIEW_KIND]
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let output = request.output;
        let built = match request.op {
            "review.show" => view::show(output),
            "review.list" | "review.requests" => view::list(output),
            "review.settled" => view::settled(output),
            "review.gating" => view::gating(output),
            "review.start" => view::start(output),
            "review.comment" => view::comment(output),
            "review.submit" => view::submit(output),
            "review.update" => view::update(output),
            "review.delete" => view::delete(output),
            "review.pending" => view::pending(output),
            "review.restamp" => view::restamp(output),
            "review.blocked" => view::blocked(output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
    }

    #[allow(clippy::too_many_lines)]
    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let actor = host.context().actor().map(str::to_string);
        let mut store = HostStore::new(host);
        match op {
            "review.blocked" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let items = crate::pending::blocked_phases(&mut store, &project).map_err(core)?;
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
                    .map(|r| {
                        rdm_core::model::parse_review_target_ref(
                            store.host_ref().kinds(),
                            &store,
                            &project,
                            r,
                        )
                    })
                    .transpose()
                    .map_err(core)?;
                let filtered = crate::ops::query_reviews(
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
                let printed = printed_format(store.host_ref().context(), op);
                review_list(&store, &project, &filtered, printed)
            }
            "review.requests" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let filtered = crate::ops::change_requests(&store, &project).map_err(core)?;
                let printed = printed_format(store.host_ref().context(), op);
                review_list(&store, &project, &filtered, printed)
            }
            "review.settled" => {
                let ItemCommentsInput {
                    project,
                    on,
                    no_body,
                } = KIT.input(raw)?;
                let item = reviewed_item(&on)?;
                let settled =
                    crate::ops::settled_comments(&mut store, &project, &item).map_err(core)?;
                KIT.output(
                    settled
                        .into_iter()
                        .map(|comment| json::settled_comment_to_json(comment, !no_body))
                        .collect::<Vec<_>>(),
                )
            }
            "review.gating" => {
                let ItemCommentsInput {
                    project,
                    on,
                    no_body,
                } = KIT.input(raw)?;
                let item = reviewed_item(&on)?;
                let gating =
                    crate::ops::gating_comments(&mut store, &project, &item).map_err(core)?;
                KIT.output(
                    gating
                        .into_iter()
                        .map(|comment| json::gating_comment_to_json(comment, !no_body))
                        .collect::<Vec<_>>(),
                )
            }
            "review.show" => {
                let ShowInput {
                    project,
                    review_id,
                    no_body,
                } = KIT.input(raw)?;
                let shown = review_now(&store, &project, &review_id, no_body)?;
                let doc = DocRef::new("review", review_id);
                KIT.with_contributed(store.host_ref(), &project, &doc, shown)
            }
            "review.start" => {
                let StartInput {
                    project,
                    on,
                    base,
                    implements,
                    follows,
                    rechecked,
                    author,
                    guidance,
                    body,
                } = KIT.input(raw)?;
                conflicts(&[("follows", follows.is_some(), "base", base.is_some())])?;
                let author = author.or(actor).ok_or_else(|| {
                    KIT.invalid_input("no review author: pass author, or call with an actor")
                })?;
                let guidance = guidance.as_deref().map(parse_guidance).transpose()?;
                let parsed = rdm_core::model::parse_review_target_ref(
                    store.host_ref().kinds(),
                    &store,
                    &project,
                    &on,
                )
                .map_err(core)?;
                // docs/specs/server/source-revisions.md#where-a-revision-is-read
                // Before anything is resolved, as the review it starts tells the
                // commits' IDs. A follow-up's base is an ancestor of the head.
                if let ReviewTarget::Change { head, .. } = &parsed {
                    let host = store.host_ref();
                    let named = [(Some(head.as_str()), "on"), (base.as_deref(), "base")];
                    for (rev, input) in named {
                        if let Some(rev) = rev {
                            refuse_unreachable(host, rev, input)
                                .map_err(|err| KIT.revision(err))?;
                        }
                    }
                }
                let mut start = crate::ops::start_target(
                    &store,
                    &project,
                    parsed,
                    crate::ops::StartRequest {
                        base: base.as_deref(),
                        implements: implements.as_deref(),
                        follows: follows.as_deref(),
                    },
                    &StartEnv {
                        store: &store,
                        project: &project,
                    },
                )?;
                crate::ops::resolve_implements(&mut store, &project, &mut start).map_err(core)?;
                let crate::ops::StartTarget {
                    target,
                    change_branch,
                    implements: implements_ref,
                    ..
                } = start;
                let doc = crate::ops::create_review(
                    &mut store,
                    CreateReview {
                        project: &project,
                        author: &author,
                        target,
                        body: body.as_deref(),
                        implements: implements_ref.map(ReviewTarget::from),
                        change_branch,
                        follows: follows.as_deref(),
                        rechecked: &rechecked,
                        guidance,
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
                    gating,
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
                let review_doc =
                    crate::ops::get_review(&store, &project, &review_id).map_err(core)?;
                if review_doc.frontmatter.state != ReviewState::Draft {
                    return Err(core(crate::Error::ReviewNotDraft(review_id.clone())));
                }
                let doc_scope = match &doc {
                    None => None,
                    Some(reference) => match &review_doc.frontmatter.target {
                        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => Some(
                            crate::ops::parse_comment_doc_ref(
                                &mut store, &project, roadmap, reference,
                            )
                            .map_err(core)?,
                        ),
                        _ => return Err(core(crate::Error::CommentDocNotApplicable)),
                    },
                };
                let document = document
                    .as_deref()
                    .map(|r| {
                        rdm_core::model::parse_review_target_ref(
                            store.host_ref().kinds(),
                            &store,
                            &project,
                            r,
                        )
                    })
                    .transpose()
                    .map_err(core)?;
                let Some(body) = crate::ops::nonblank(Some(body)) else {
                    return Err(KIT.invalid_input("comment body must not be empty"));
                };
                let needs_source =
                    matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. })
                        && (has_quote || path.is_some());
                if intended_path.is_some() {
                    refuse_unreachable_change(store.host_ref(), &review_doc.frontmatter.target)?;
                }
                // The anchor's source reads go through the host the write
                // needs too: they are made once now, recorded, and replayed
                // while the comment is written.
                let anchor = if needs_source {
                    let ReviewTarget::Change { head, base } = &review_doc.frontmatter.target else {
                        unreachable!("needs_source implies a change review");
                    };
                    let host = store.host_ref();
                    let source = change_source(host)?;
                    refuse_unreachable_change(host, &review_doc.frontmatter.target)?;
                    let recording = rdm_extkit::replay::Recording::new(&source);
                    // Its outcome is the write's: only the reads matter here.
                    let _ = crate::change::derive_change_anchor(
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
                let added = crate::ops::add_comment_with_anchor(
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
                        gating,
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
                if let Some(refusal) = &added.refusal {
                    store.host().warn(KIT.warning(
                        "anchor-refused",
                        format!("anchor refused ({refusal}); stored whole-document"),
                    ));
                }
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
                    let existing =
                        crate::ops::get_review(&store, &project, &review_id).map_err(core)?;
                    if crate::ops::blank_summary_refused(body.as_deref(), &existing.body) {
                        return Err(KIT.invalid_input(
                            "refusing to replace the review's non-empty summary with a blank body",
                        ));
                    }
                }
                if let Some(b) = crate::ops::nonblank(body) {
                    crate::ops::set_summary(&mut store, &project, &review_id, BodyUpdate::Set(b))
                        .map_err(core)?;
                }
                crate::ops::submit_review(&mut store, &project, &review_id, verdict)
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
                if comment.is_none()
                    && (status.is_some() || applied_commit.is_some() || reply.is_some())
                {
                    return Err(
                        KIT.invalid_input("status, applied_commit and reply require comment")
                    );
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
                            crate::ops::get_review(&store, &project, &review_id).map_err(core)?;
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
                    crate::ops::update_comment(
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
                    crate::ops::update_review(&mut store, &project, &review_id, transition)
                        .map_err(core)?;
                }
                review_now(&store, &project, &review_id, false)
            }
            "review.pending" | "review.restamp" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let items =
                    crate::pending::pending_review_items(&mut store, &project).map_err(core)?;
                let host = store.host_ref();
                let checkout = host.repo_attached(RepoRole::Checkout, rdm_host::RepoFacet::Changes);
                let branch = if checkout {
                    host.repo_current_branch(RepoRole::Checkout).ok().flatten()
                } else {
                    None
                };
                let in_scope = crate::pending::filter_in_scope(items, branch.as_deref(), &|sha| {
                    rdm_extkit::status::is_ancestor(host, sha, "HEAD").unwrap_or(true)
                });
                if op == "review.pending" {
                    return Ok(Value::Array(
                        in_scope
                            .iter()
                            .map(crate::pending::pending_item_json)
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
                    crate::pending::restamps(in_scope, head.as_deref(), branch.as_deref());
                for item in &restamped {
                    crate::pending::restamp(
                        &mut store,
                        &project,
                        item,
                        head.as_deref().unwrap_or_default(),
                    )
                    .map_err(core)?;
                }
                Ok(crate::pending::restamps_json(
                    &project,
                    head.as_deref(),
                    &restamped,
                ))
            }
            "review.annotations" => {
                let AnnotationsInput { project, query } = KIT.input(raw)?;
                // With no source attached, every existence question is
                // unanswerable, and the comment-target rungs choose
                // fail-open, as they do for a reader with no source.
                let source = HostChangeSource::new(store.host_ref(), RepoRole::Source);
                let parts = crate::ops::comment_annotations(
                    store.host_ref().kinds(),
                    &store,
                    &source,
                    &project,
                    &query,
                )
                .map_err(core)?;
                let parts = parts
                    .into_iter()
                    .map(|found| {
                        Ok(json!({
                            "document": found.document.label(),
                            "part": found.part,
                            "target": serde_json::to_value(&found.target)
                                .map_err(|err| KIT.internal("serialize", err.to_string()))?,
                        }))
                    })
                    .collect::<Result<Vec<_>, ExtensionError>>()?;
                Ok(json!({ "parts": parts }))
            }
            "review.records" => {
                let RecordsInput { project, no_body } = KIT.input(raw)?;
                let reviews = crate::io::list_reviews(&store, &project).map_err(core)?;
                KIT.output(
                    reviews
                        .iter()
                        .map(|(id, doc)| json::review_record_to_json(id, doc, !no_body))
                        .collect::<Vec<_>>(),
                )
            }
            "review.add-comment" => {
                let AddCommentInput {
                    project,
                    review_id,
                    body,
                    doc,
                    anchor,
                    line,
                    anchor_state,
                    intended_path,
                    document,
                } = KIT.input(raw)?;
                let has_anchor = anchor.is_some();
                conflicts(&[
                    ("anchor", has_anchor, "line", line.is_some()),
                    ("anchor", has_anchor, "anchor_state", anchor_state.is_some()),
                    (
                        "anchor",
                        has_anchor,
                        "intended_path",
                        intended_path.is_some(),
                    ),
                    ("anchor", has_anchor, "document", document.is_some()),
                ])?;
                let body = comment_body(body)?;
                let review_doc =
                    crate::ops::get_review(&store, &project, &review_id).map_err(core)?;
                if has_anchor || intended_path.is_some() {
                    refuse_unreachable_change(store.host_ref(), &review_doc.frontmatter.target)?;
                }
                let doc = doc
                    .map(|reference| {
                        comment_doc(&mut store, &project, &review_doc.frontmatter, &reference)
                    })
                    .transpose()?;
                let document = document
                    .as_deref()
                    .map(|r| {
                        rdm_core::model::parse_review_target_ref(
                            store.host_ref().kinds(),
                            &store,
                            &project,
                            r,
                        )
                    })
                    .transpose()
                    .map_err(core)?;
                let comment = AddComment {
                    project: &project,
                    review_id: &review_id,
                    body: &body,
                    doc,
                    anchor,
                    anchor_state: KIT.parse::<AnchorState>(anchor_state)?,
                    intended_path: intended_path.as_deref(),
                    document,
                    gating: false,
                };
                match KIT.parse::<LineRange>(line)? {
                    Some(lines) => {
                        crate::ops::add_comment_with_anchor(
                            &mut store,
                            None::<&rdm_kernel::source::MemorySourceRepo>,
                            comment,
                            AnchorRequest {
                                lines: Some(lines),
                                ..Default::default()
                            },
                            OnAnchorFailure::Refuse,
                        )
                        .map_err(core)?;
                    }
                    None => {
                        crate::ops::add_comment(&mut store, comment).map_err(core)?;
                    }
                }
                review_now(&store, &project, &review_id, false)
            }
            "review.edit-comment" => {
                let EditCommentInput {
                    project,
                    review_id,
                    comment,
                    body,
                    anchor,
                    doc,
                    status,
                    applied_commit,
                    reply,
                } = KIT.input(raw)?;
                let body = body.map(comment_body).transpose()?;
                let review_doc =
                    crate::ops::get_review(&store, &project, &review_id).map_err(core)?;
                if matches!(anchor, Some(Some(_))) {
                    refuse_unreachable_change(store.host_ref(), &review_doc.frontmatter.target)?;
                }
                let doc = match doc {
                    None => DocUpdate::Keep,
                    Some(None) => DocUpdate::Clear,
                    Some(Some(reference)) => DocUpdate::Set(comment_doc(
                        &mut store,
                        &project,
                        &review_doc.frontmatter,
                        &reference,
                    )?),
                };
                let anchor = match anchor {
                    None => AnchorUpdate::Keep,
                    Some(None) => AnchorUpdate::Clear,
                    Some(Some(anchor)) => AnchorUpdate::Set(anchor),
                };
                let applied = applied_commit
                    .as_deref()
                    .map(|sha| applied_commit_in(&store, &review_doc.frontmatter.target, sha))
                    .transpose()?;
                crate::ops::update_comment(
                    &mut store,
                    UpdateComment {
                        project: &project,
                        review_id: &review_id,
                        comment_id: comment,
                        body: body.as_deref(),
                        anchor,
                        doc,
                        status: KIT.parse::<ReviewCommentStatus>(status)?,
                        applied_commit: applied.as_ref().map(|(sha, _)| sha.as_str()),
                        applied_commit_repo: applied.as_ref().map(|(_, repo)| *repo),
                        reply: reply.as_deref(),
                    },
                )
                .map_err(core)?;
                review_now(&store, &project, &review_id, false)
            }
            "review.remove-comment" => {
                let RemoveCommentInput {
                    project,
                    review_id,
                    comment,
                } = KIT.input(raw)?;
                crate::ops::remove_comment(&mut store, &project, &review_id, comment)
                    .map_err(core)?;
                review_now(&store, &project, &review_id, false)
            }
            "review.anchor-selection" => {
                let AnchorSelectionInput {
                    project,
                    review_id,
                    doc,
                    start,
                    end,
                    text,
                } = KIT.input(raw)?;
                let review_doc =
                    crate::ops::get_review(&store, &project, &review_id).map_err(core)?;
                let doc = doc
                    .map(|reference| {
                        comment_doc(&mut store, &project, &review_doc.frontmatter, &reference)
                    })
                    .transpose()?;
                // The current body, not the `created_commit` one a typed
                // quote is pinned to: the offsets index the body the client
                // rendered, which is the current one.
                let body = crate::anchor::current_body_for_comment(
                    store.host_ref().kinds(),
                    &store,
                    &project,
                    &review_doc.frontmatter,
                    doc.as_ref(),
                )
                .map_err(core)?;
                let anchor = match crate::selection::anchor_from_selection(&body, start, end, &text)
                {
                    crate::selection::SelectionOutcome::Anchored(anchor) => Some(anchor),
                    crate::selection::SelectionOutcome::NoAnchor => None,
                };
                KIT.output(json!({ "anchor": anchor }))
            }
            "review.counts" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let counts = crate::ops::count_open_reviews(&store, &project).map_err(core)?;
                let entries =
                    |map: &std::collections::HashMap<String, crate::ops::ReviewCounts>| {
                        map.iter()
                            .map(|(slug, c)| {
                                (
                                    slug.clone(),
                                    json!({
                                        "open_reviews": c.open_reviews,
                                        "open_comments": c.open_comments,
                                    }),
                                )
                            })
                            .collect::<serde_json::Map<String, Value>>()
                    };
                Ok(json!({
                    "roadmaps": entries(&counts.roadmaps),
                    "tasks": entries(&counts.tasks),
                }))
            }
            "review.on-document" => {
                let OnDocumentInput {
                    project,
                    on,
                    drafts,
                } = KIT.input(raw)?;
                let on = rdm_core::model::parse_review_target_ref(
                    store.host_ref().kinds(),
                    &store,
                    &project,
                    &on,
                )
                .map_err(core)?;
                if matches!(on, ReviewTarget::Change { .. }) {
                    return Err(KIT.invalid_input(
                        "on names a document: a roadmap, phase, task or plan, not a change",
                    ));
                }
                let reviews = reviews_on_document(&mut store, &project, &on, drafts)?;
                review_list(&store, &project, &reviews, None)
            }
            "review.delete" => {
                let DeleteInput {
                    project,
                    review_id,
                    force,
                } = KIT.input(raw)?;
                crate::ops::delete_review(&mut store, &project, &review_id, force).map_err(core)?;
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
        let kinds = rdm_core::vocabulary::base_registry();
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
        // Every review command but `review source` (the worktrees
        // extension's) shapes as `rdm review <verb>`, described through the
        // shared vocabulary; the operations other extensions call are no
        // command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        for op in [
            "review.blocked",
            "review.list",
            "review.requests",
            "review.settled",
            "review.gating",
            "review.show",
            "review.start",
            "review.comment",
            "review.submit",
            "review.update",
            "review.pending",
            "review.restamp",
            "review.delete",
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            let (group, verb) = op.split_once('.').unwrap();
            assert_eq!(shape.path, [group, verb]);
            assert_eq!(shape.project.as_deref(), Some("project"), "{op}");
            assert!(spec.view, "{op}");
        }
        for op in [
            "review.annotations",
            "review.records",
            "review.add-comment",
            "review.edit-comment",
            "review.remove-comment",
            "review.anchor-selection",
            "review.counts",
            "review.on-document",
        ] {
            let (_, spec) = host.operation(op).unwrap();
            assert!(spec.hints.command.is_none(), "{op}");
            assert!(!spec.view, "{op}");
        }
    }
}
