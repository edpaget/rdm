//! The `roadmaps` extension: its operation specs and the dispatch of each
//! operation to the crate's roadmap and phase logic.

use rdm_core::model::{Difficulty, ModelTier, Priority};
use rdm_core::ops::{
    BodyUpdate, DifficultyUpdate, GateOverrideUpdate, ModelTierUpdate, PriorityUpdate, TagsUpdate,
    TitleUpdate,
};
use rdm_extkit::Kit;
use rdm_extkit::last_changed::LastChanged;
use rdm_extkit::schema::{
    array_of, boolean, described, enum_of, integer, object, object_with, project, slug, string,
    strings, with_contributed, with_last_changed,
};
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterFlag, AdapterHints, BodyInput, CommandHint, Extension, ExtensionError, FlagHint, Host,
    HostStore, Manifest, OperationSpec, View, ViewRequest,
};
use rdm_kernel::kind::DocRef;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Error;
use crate::json;
use crate::ops::phase::{CreatePhase, PhaseFilter};
use crate::ops::roadmap::{CreateRoadmap, RoadmapQuery, RoadmapSort};
use crate::promote;

/// The built-in `roadmaps` extension.
#[derive(Debug, Default)]
pub struct RoadmapsExtension;

impl RoadmapsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "roadmaps";

    /// The extension.
    #[must_use]
    pub fn new() -> RoadmapsExtension {
        RoadmapsExtension
    }
}

const KIT: Kit = Kit::new(RoadmapsExtension::NAME);

const PRIORITIES: &[&str] = &["low", "medium", "high", "critical"];
const DIFFICULTIES: &[&str] = &["trivial", "easy", "moderate", "hard"];
const TIERS: &[&str] = &["small", "medium", "large", "frontier"];
const STATUSES: &[&str] = &[
    "not-started",
    "in-progress",
    "needs-review",
    "reviewed",
    "done",
    "blocked",
    "wont-fix",
];
const SORTS: &[&str] = &["alphabetical", "priority"];

/// The keys every roadmap (`roadmap show --format json`) carries, and the
/// ones it may: `body` is the property `roadmap show --numbered` prints.
fn roadmap_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind", "slug", "ref", "project", "title", "phases"],
        "properties": {
            "kind": { "const": "roadmap" },
            "project": string(),
            "slug": string(),
            "ref": string(),
            "review_ref": string(),
            "title": string(),
            "total_phases": integer(0),
            "done_phases": integer(0),
            "progress": string(),
            "status": enum_of(ROADMAP_STATUSES),
            "phases": array_of(phase_summary_schema()),
            "dependencies": strings(),
            "priority": enum_of(PRIORITIES),
            "tags": strings(),
            "body": string(),
            "revision": string()
        }
    })
}

/// The keys `roadmap.show` returns: [`roadmap_schema`]'s, with the fields
/// extensions add and the last change of the roadmap and of each phase.
fn shown_roadmap_schema() -> Value {
    let mut schema = with_last_changed(with_contributed(roadmap_schema()));
    schema["properties"]["phases"] = array_of(with_last_changed(phase_summary_schema()));
    schema
}

/// The keys every roadmap summary (`roadmap list --format json`) carries.
fn summary_schema() -> Value {
    let mut schema = object_with(&[
        "slug",
        "ref",
        "title",
        "done_phases",
        "total_phases",
        "status",
    ]);
    schema["properties"] = json!({ "status": enum_of(ROADMAP_STATUSES) });
    schema
}

/// The statuses a roadmap's phases compute it to
/// ([`computed_status`](crate::ops::roadmap::computed_status)).
const ROADMAP_STATUSES: &[&str] = &["not-started", "in-progress", "done"];

/// The keys every phase (`phase show --format json`) carries, and the ones
/// it may: `body` is the property `phase show --numbered` prints.
fn phase_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind", "project", "stem", "ref", "roadmap", "title", "status"],
        "properties": {
            "kind": { "const": "phase" },
            "project": string(),
            "stem": string(),
            "phase": integer(0),
            "title": string(),
            "status": string(),
            "tags": strings(),
            "completed": string(),
            "commit": string(),
            "started_head": string(),
            "difficulty": string(),
            "model": string(),
            "blocked_reason": string(),
            "gate_override": { "type": "object" },
            "revision": string(),
            "roadmap": string(),
            "ref": string(),
            "review_ref": string(),
            "prev_phase": string(),
            "next_phase": string(),
            "plans": array_of(json!({ "type": "object" })),
            "body": string(),
            "estimate_snapshot": string()
        }
    })
}

/// The keys every phase summary (`phase list --format json`) carries.
fn phase_summary_schema() -> Value {
    object_with(&["stem", "ref", "number", "title", "status"])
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
/// shared rendering vocabulary ([`RoadmapsExtension::view`]).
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

/// The hints of an `rdm roadmap <verb>` or `rdm phase <verb>` command:
/// placed as `<group> <verb>`, its `project` resolved as every command
/// resolves one, and `positional` in order.
fn command(positional: &[&str]) -> AdapterHints {
    AdapterHints::default()
        .positional(positional)
        .project("project")
        .command(CommandHint::default())
}

/// The help of `--no-edit` on a command whose body is never edited.
const NO_EDIT_HELP: &str = "Suppress interactive editor for body content";

/// The help of a roadmap body flag: the text is verbatim and wins over
/// stdin.
const BODY_HELP: &str = "Body content for the roadmap. Accepts any text verbatim (backticks, \
em-dashes, other Unicode/punctuation included) and always takes precedence over stdin — stdin \
is never read once this is set";

/// The help of `--numbered` on a show command.
const NUMBERED_HELP: &str = "Print only the body, each line prefixed with its 1-based number \
(`cat -n` style: the number right-aligned in 6 columns, a tab, then the line) — the numbering \
`review comment --line` anchors to. Composes with `--at`; refused with `--format json`/`table`";

/// The help of a phase body flag: the text is verbatim and wins over stdin.
const PHASE_BODY_HELP: &str = "Body content for the phase. Accepts any text verbatim \
(backticks, em-dashes, other Unicode/punctuation included) and always takes precedence over \
stdin — stdin is never read once this is set";

/// The help of a phase command's `<stem>`.
const STEM_HELP: &str = "Phase stem or number (e.g. phase-1-core or 1)";

/// The hints of `rdm phase update`: the body from `--body` only, the
/// conflicts the derived command declared — `--expected-estimate-snapshot`
/// is a conditional estimate, so it takes `--difficulty` and refuses every
/// other change — and the adapter's `--override-gate` and `--no-edit`.
fn phase_update_hints() -> AdapterHints {
    let mut hints = command(&["stem"])
        .body("body", BodyInput::Flag)
        .flag("start_commit", FlagHint::default().value_name("SHA"))
        .conflict("tags", "add_tag")
        .conflict("tags", "remove_tag")
        .conflict("difficulty", "clear_difficulty")
        .conflict("model", "clear_model")
        .conflict("body", "clear_body")
        .conflict("reason", "clear_reason");
    for other in [
        "status",
        "title",
        "tags",
        "add_tag",
        "remove_tag",
        "clear_difficulty",
        "model",
        "clear_model",
        "clear_body",
        "reason",
        "clear_reason",
        "commit",
        "start_commit",
    ] {
        hints = hints.conflict("expected_estimate_snapshot", other);
    }
    hints
        .requires("expected_estimate_snapshot", "difficulty")
        .adapter_flag(AdapterFlag::context(
            "override-gate",
            "gate.override",
            Some("REASON"),
            Some(
                "Operator bypass of the `reviewed` gate's record checks, with the reason \
                 recorded on the phase. Waives the approved-plan and approving-change-review \
                 preconditions only — a dirty worktree still refuses. Requires `--status \
                 reviewed`. Operator-only: it is for a human who has decided to waive the \
                 record checks, and no automated lane passes it",
            ),
        ))
        .adapter_flag(AdapterFlag::ignored("no-edit", Some(NO_EDIT_HELP)))
}

/// The `project` property of a roadmap command.
fn project_property(description: &str) -> Value {
    described(project(), description)
}

/// The `slug` property of a roadmap command.
fn slug_property(description: &str) -> Value {
    described(slug(), description)
}

#[allow(clippy::too_many_lines)]
fn operations() -> Vec<OperationSpec> {
    let h = |positional: &[&str]| rdm_extkit::hints(positional, None);
    let removed = || object_with(&["removed"]);
    [
        Op {
            name: "roadmap.create",
            summary: "Create a roadmap",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project to create the roadmap in"),
                "slug": slug_property("Roadmap slug"),
                "title": described(string(), "Human-readable title"),
                "priority": described(enum_of(PRIORITIES), "Priority level"),
                "tags": described(strings(), "Comma-separated tags"),
                "body": described(string(), BODY_HELP)
            }),
            output: roadmap_schema(),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Editor)
                .command(CommandHint::default().group_about("Manage roadmaps")),
        },
        Op {
            name: "roadmap.show",
            summary: "Show a roadmap with its phases",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "slug": slug_property("Roadmap slug"),
                "no_body": described(boolean(), "Suppress body content in output"),
                "at": described(slug(), "Read the body as it was at a specific git revision")
            }),
            output: shown_roadmap_schema(),
            mutates: false,
            hints: command(&["slug"])
                .adapter_flag(AdapterFlag::numbered(
                    "numbered",
                    "body",
                    Some(NUMBERED_HELP),
                ))
                .conflict("numbered", "no_body"),
        },
        Op {
            name: "roadmap.get",
            summary: "Read one roadmap's own document, without reading its phases",
            required: &["project", "slug"],
            properties: json!({ "project": project(), "slug": slug() }),
            output: object_with(&["kind", "slug", "ref", "project", "title"]),
            mutates: false,
            hints: h(&["slug"]),
        },
        Op {
            name: "roadmap.update",
            summary: "Update a roadmap's title, priority, tags or body",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "slug": slug_property("Roadmap slug"),
                "title": described(
                    string(),
                    "New title (renames the roadmap in place; the slug is unchanged)"
                ),
                "priority": described(enum_of(PRIORITIES), "New priority level"),
                "clear_priority": described(boolean(), "Remove the priority from this roadmap"),
                "tags": described(strings(), "New comma-separated tags (replaces existing)"),
                "add_tag": described(
                    strings(),
                    "Add tag(s) to the current list; others are kept. Repeatable and \
                     comma-separated"
                ),
                "remove_tag": described(
                    strings(),
                    "Remove tag(s) from the current list; others are kept, and removing the \
                     last tag leaves none. Repeatable and comma-separated"
                ),
                "body": described(string(), BODY_HELP),
                "clear_body": described(
                    boolean(),
                    "Clear an existing body (replace it with an empty string)"
                )
            }),
            output: roadmap_schema(),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Flag)
                .conflict("priority", "clear_priority")
                .conflict("tags", "add_tag")
                .conflict("tags", "remove_tag")
                .conflict("body", "clear_body")
                .adapter_flag(AdapterFlag::ignored("no-edit", Some(NO_EDIT_HELP))),
        },
        Op {
            name: "roadmap.list",
            summary: "List roadmaps with their phases",
            required: &["project"],
            properties: json!({
                "project": project_property("Project to list roadmaps for"),
                "archived": described(boolean(), "Show archived roadmaps instead of active ones"),
                "sort": described(enum_of(SORTS), "Sort order (alphabetical or priority)"),
                "priority": described(enum_of(PRIORITIES), "Filter by priority level"),
                "tag": described(
                    strings(),
                    "Filter by tag. Repeat to require multiple tags (AND)"
                )
            }),
            output: array_of(with_last_changed(summary_schema())),
            mutates: false,
            hints: command(&[]).flag("tag", FlagHint::default().comma_separated(false)),
        },
        Op {
            name: "roadmap.overview",
            summary: "List the roadmaps of a project, or of every project",
            required: &[],
            properties: json!({
                "project": project_property("Project to list roadmaps for"),
                "all": described(boolean(), "List all projects and roadmaps"),
                "tag": described(
                    strings(),
                    "Filter by tag. Repeat to require multiple tags (AND)"
                )
            }),
            output: array_of(with_last_changed(object_with(&[
                "project",
                "slug",
                "ref",
                "title",
                "done_phases",
                "total_phases",
            ]))),
            mutates: false,
            hints: command(&[])
                .flag("tag", FlagHint::default().comma_separated(false))
                .command(CommandHint::default().path(&["list"]).about(
                    "Each entry names its project. With `--all`, every project's roadmaps are \
                     listed and no project need resolve; the tag filter applies per project.",
                )),
        },
        Op {
            name: "roadmap.depend",
            summary: "Make a roadmap depend on another",
            required: &["project", "slug", "on"],
            properties: json!({
                "project": project_property("Project the roadmaps belong to"),
                "slug": slug_property("Roadmap slug that will depend on another"),
                "on": slug_property("The roadmap to depend on")
            }),
            output: roadmap_schema(),
            mutates: true,
            hints: command(&["slug"]),
        },
        Op {
            name: "roadmap.undepend",
            summary: "Remove a roadmap's dependency on another",
            required: &["project", "slug", "on"],
            properties: json!({
                "project": project_property("Project the roadmaps belong to"),
                "slug": slug_property("Roadmap slug to remove a dependency from"),
                "on": slug_property("The dependency to remove")
            }),
            output: roadmap_schema(),
            mutates: true,
            hints: command(&["slug"]),
        },
        Op {
            name: "roadmap.delete",
            summary: "Delete a roadmap and its phases; irreversible, so `force` must be set",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "slug": slug_property("Roadmap slug to delete"),
                "force": described(boolean(), "Confirm deletion (required)")
            }),
            output: object_with(&["deleted"]),
            mutates: true,
            hints: command(&["slug"]),
        },
        Op {
            name: "roadmap.split",
            summary: "Move phases of a roadmap into a new roadmap",
            required: &["project", "slug", "phases", "into", "title"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "slug": slug_property("Source roadmap slug"),
                "phases": described(
                    json!({ "type": "array", "items": slug(), "minItems": 1 }),
                    "Phase stems or numbers to extract"
                ),
                "into": slug_property("Slug for the new roadmap"),
                "title": described(string(), "Title for the new roadmap"),
                "depends_on": described(
                    boolean(),
                    "Add a dependency from the new roadmap on the source"
                )
            }),
            output: roadmap_schema(),
            mutates: true,
            hints: command(&["slug"])
                .flag(
                    "phases",
                    FlagHint::default().multiple_values().comma_separated(false),
                )
                .command(CommandHint::default().about(
                    "Phases keep their file names; references to the phases that stay behind \
                     are unaffected, and an extracted phase is then named under the new \
                     roadmap.",
                )),
        },
        Op {
            name: "roadmap.archive",
            summary: "Archive a roadmap",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "slug": slug_property("Roadmap slug to archive"),
                "force": described(boolean(), "Archive even if some phases are not done")
            }),
            output: object_with(&["archived"]),
            mutates: true,
            hints: command(&["slug"]),
        },
        Op {
            name: "roadmap.unarchive",
            summary: "Restore an archived roadmap",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "slug": slug_property("Roadmap slug to restore")
            }),
            output: object_with(&["unarchived"]),
            mutates: true,
            hints: command(&["slug"]),
        },
        Op {
            name: "roadmap.deps",
            summary: "The dependency graph of a project's roadmaps: each roadmap that depends \
                      on others, with the roadmaps it depends on",
            required: &["project"],
            properties: json!({
                "project": project_property("Project to show dependencies for")
            }),
            output: array_of(object_with(&["slug", "depends_on"])),
            mutates: false,
            hints: command(&[]),
        },
        Op {
            name: "phase.create",
            summary: "Create a phase in a roadmap",
            required: &["project", "roadmap", "slug"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap to add the phase to"),
                "slug": slug_property(
                    "Phase slug; the phase's file is `<slug>.md` (`roadmap` and `phase-<n>-…` \
                     slugs are refused)"
                ),
                "title": described(string(), "Human-readable title"),
                "number": described(
                    integer(1),
                    "Explicit phase number (auto-assigned if omitted). A number a phase already \
                     holds inserts the new phase there, moving that phase and every later one up \
                     by one"
                ),
                "tags": described(strings(), "Comma-separated tags"),
                "difficulty": described(
                    enum_of(DIFFICULTIES),
                    "Estimated difficulty (trivial, easy, moderate, hard)"
                ),
                "model": described(
                    enum_of(TIERS),
                    "Model tier that should run the phase (small, medium, large, frontier)"
                ),
                "body": described(string(), PHASE_BODY_HELP)
            }),
            output: phase_schema(),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Editor)
                .command(CommandHint::default().group_about("Manage phases")),
        },
        Op {
            name: "phase.list",
            summary: "List a roadmap's phases",
            required: &["project", "roadmap"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap to list phases for"),
                "active": described(
                    boolean(),
                    "Show only active work: in-progress, needs-review, and reviewed phases"
                )
            }),
            output: array_of(with_last_changed(phase_summary_schema())),
            mutates: false,
            hints: command(&[]),
        },
        Op {
            name: "phase.show",
            summary: "Show a phase, with its neighbours and the plans implementing it",
            required: &["project", "roadmap", "stem"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap the phase belongs to"),
                "stem": slug_property(STEM_HELP),
                "no_body": described(boolean(), "Suppress body content in output"),
                "at": described(slug(), "Read the body as it was at a specific git revision")
            }),
            output: with_last_changed(with_contributed(phase_schema())),
            mutates: false,
            hints: command(&["stem"])
                .adapter_flag(AdapterFlag::numbered(
                    "numbered",
                    "body",
                    Some(NUMBERED_HELP),
                ))
                .conflict("numbered", "no_body"),
        },
        Op {
            name: "phase.get",
            summary: "Read one phase alone, without its neighbours or implementing plans",
            required: &["project", "roadmap", "stem"],
            properties: json!({ "project": project(), "roadmap": slug(), "stem": slug() }),
            output: phase_schema(),
            mutates: false,
            hints: h(&["stem"]),
        },
        Op {
            name: "phase.history",
            summary: "List every committed revision of a phase, oldest first",
            required: &["project", "roadmap", "stem"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap the phase belongs to"),
                "stem": slug_property(STEM_HELP)
            }),
            output: array_of(object_with(&["sha", "committed_at", "summary", "state"])),
            mutates: false,
            hints: command(&["stem"]).command(CommandHint::default().about(
                "Each revision with its status and difficulty at that revision (`--format \
                 json`: the full frontmatter and body of each).",
            )),
        },
        Op {
            name: "phase.update",
            summary: "Update a phase: status (gated at reviewed), estimate, fields, body, stamps",
            required: &["project", "roadmap", "stem"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap the phase belongs to"),
                "stem": slug_property(STEM_HELP),
                "expected_estimate_snapshot": described(
                    slug(),
                    "Apply difficulty/body only if this full phase snapshot still matches and \
                     both difficulty and model remain unset. From phase show JSON"
                ),
                "status": described(enum_of(STATUSES), "New status (omit to preserve existing)"),
                "title": described(
                    string(),
                    "New title (renames the phase in place; the stem/number is unchanged)"
                ),
                "tags": described(strings(), "New comma-separated tags (replaces existing)"),
                "add_tag": described(
                    strings(),
                    "Add tag(s) to the current list; others are kept. Repeatable and \
                     comma-separated"
                ),
                "remove_tag": described(
                    strings(),
                    "Remove tag(s) from the current list; others are kept, and removing the \
                     last tag leaves none. Repeatable and comma-separated"
                ),
                "difficulty": described(
                    enum_of(DIFFICULTIES),
                    "New estimated difficulty (trivial, easy, moderate, hard)"
                ),
                "clear_difficulty": described(boolean(), "Remove the difficulty from this phase"),
                "model": described(
                    enum_of(TIERS),
                    "New model tier (small, medium, large, frontier)"
                ),
                "clear_model": described(boolean(), "Remove the model tier from this phase"),
                "body": described(string(), PHASE_BODY_HELP),
                "clear_body": described(
                    boolean(),
                    "Clear an existing body (replace it with an empty string)"
                ),
                "reason": described(
                    string(),
                    "Escalation reason to record when parking the phase as blocked"
                ),
                "clear_reason": described(
                    boolean(),
                    "Remove the recorded blocked reason from this phase"
                ),
                "commit": described(string(), "Git commit SHA to associate with phase completion"),
                "start_commit": described(
                    string(),
                    "Records this phase's write-once `started_head` — the full commit SHA the \
                     roadmap worktree was at when this phase's own work began — so `rdm review \
                     source`'s default base reviews exactly this phase's commits rather than \
                     every earlier phase's too. Independent of `--status`: pass alone, or \
                     combined with any status transition. Refuses to overwrite an \
                     already-recorded value"
                ),
                "source": described(
                    string(),
                    "Existing registered source checkout (task bindings also require --base)"
                ),
                "base": described(string(), "Explicit committed review base"),
                "expected_head": described(
                    string(),
                    "Full expected source HEAD; refuse a moved checkout"
                ),
                "expected_branch": described(string(), "Expected source branch"),
                "no_code": described(
                    boolean(),
                    "Declare an intentional review with no committed code diff"
                )
            }),
            output: object_with(&["phase"]),
            mutates: true,
            hints: phase_update_hints(),
        },
        Op {
            name: "phase.remove",
            summary: "Remove a phase from a roadmap",
            required: &["project", "roadmap", "stem"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap the phase belongs to"),
                "stem": slug_property(STEM_HELP)
            }),
            output: removed(),
            mutates: true,
            hints: command(&["stem"]),
        },
        Op {
            name: "phase.renumber",
            summary: "Reorder a roadmap's phases without renaming a file: move one, or set the \
                      whole order",
            required: &["project", "roadmap"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap whose phases to reorder"),
                "stem": slug_property("Phase stem or number to move (with --to)"),
                "to": described(integer(1), "New 1-based position for the phase"),
                "order": described(
                    json!({ "type": "array", "items": slug(), "minItems": 1 }),
                    "The whole order: every phase of the roadmap exactly once (stems or \
                     numbers, space- or comma-separated)"
                )
            }),
            output: array_of(phase_summary_schema()),
            mutates: true,
            hints: command(&["stem"])
                .flag("order", FlagHint::default().multiple_values())
                .conflict("stem", "order")
                .requires("stem", "to")
                .requires("to", "stem")
                .required_unless("stem", "order")
                .command(CommandHint::default().about(
                    "Numbers the phases 1..=N: move one phase with `<stem> --to <n>`, or set \
                     the whole order with `--order`. Only each phase's `phase:` field and the \
                     roadmap's `phases` list change; no file is renamed, so every link and \
                     review target keeps naming the same phase.",
                )),
        },
        Op {
            name: "phase.split",
            summary: "Add a phase beside an existing one from given bodies, renumbering the \
                      roadmap without renaming a file",
            required: &["project", "roadmap", "stem", "slug", "title"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap the phase belongs to"),
                "stem": slug_property("Stem or number of the phase to split"),
                "slug": slug_property(
                    "The new phase's slug; its file is `<slug>.md` (refused as `phase create` \
                     refuses it)"
                ),
                "title": described(string(), "The new phase's title"),
                "body": described(
                    string(),
                    "The new phase's body. Accepts any text verbatim (backticks, em-dashes, \
                     other Unicode/punctuation included) and always takes precedence over stdin \
                     — stdin is never read once this is set"
                ),
                "source_body": described(
                    string(),
                    "A new body for the source phase (kept as it is when omitted)"
                ),
                "before": described(
                    boolean(),
                    "Insert the new phase ahead of the source instead of after it"
                )
            }),
            output: phase_schema(),
            mutates: true,
            hints: command(&["stem"]).body("body", BodyInput::Editor).command(
                CommandHint::default().about(
                    "Adds the new phase right after the source (or before it, with \
                     `--before`) and numbers the roadmap's phases 1..=N. rdm never decides \
                     where to cut the prose: `--body` is the new phase's body and \
                     `--source-body`, if given, replaces the source's. No file is renamed; \
                     reviews and links of the source stay on it. A `done` or `wont-fix` phase \
                     cannot be split.",
                ),
            ),
        },
        Op {
            name: "phase.next",
            summary: "The next actionable phase of a roadmap",
            required: &["project", "roadmap"],
            properties: json!({
                "project": project_property("Project the roadmap belongs to"),
                "roadmap": slug_property("Roadmap to resolve the next actionable phase for")
            }),
            output: object_with(&["result"]),
            mutates: false,
            hints: command(&[]).command(CommandHint::default().path(&["next"]).about(
                "The lowest-numbered not-started or in-progress phase, once every roadmap \
                 this one depends on is done. A parked (blocked) phase before it stops the \
                 roadmap: it is named with its reason, and no phase is offered until it is set \
                 to in-progress or wont-fix. Read-only: \"stopped at a parked phase\", \
                 \"blocked on dependencies\" and \"nothing actionable\" are answers, not \
                 errors, so all four exit 0.",
            )),
        },
        Op {
            name: "roadmap.records",
            summary: "Every roadmap of a project with its computed status and its phases",
            required: &["project"],
            properties: json!({ "project": project(), "lenient": boolean() }),
            output: array_of(object_with(&["slug", "title", "status", "phases"])),
            mutates: false,
            hints: h(&[]),
        },
        Op {
            name: "phase.stamp-review",
            summary: "Set a phase to needs-review with a review stamp",
            required: &["project", "roadmap", "stem", "sha"],
            properties: json!({
                "project": project(),
                "roadmap": slug(),
                "stem": slug(),
                "sha": string(),
                "branch": string()
            }),
            output: phase_schema(),
            mutates: true,
            hints: h(&["stem"]),
        },
        Op {
            name: "roadmap.promote",
            summary: "Promote a task to a new roadmap, or fold it into one as a phase",
            required: &["project", "task_slug"],
            properties: json!({
                "project": project_property("Project the task belongs to"),
                "task_slug": slug_property("Task slug to promote"),
                "roadmap_slug": slug_property(
                    "Roadmap slug for a brand-new roadmap (1:1 promotion). Mutually exclusive \
                     with `--into`"
                ),
                "into": slug_property(
                    "Slug of an existing roadmap to fold the task into as a new trailing \
                     phase. Mutually exclusive with `--roadmap-slug`"
                ),
                "body": described(
                    string(),
                    "Phase body content when consolidating via `--into`. Accepts any text \
                     verbatim and always takes precedence over stdin"
                )
            }),
            output: json!({ "type": "object" }),
            mutates: true,
            // The body is the folded phase's, so it and the editor's
            // `--no-edit` require `--into`. clap counts a requirement met
            // when it conflicts with a given argument, as `--into` does
            // with `--roadmap-slug`, so each also conflicts with that.
            hints: command(&["task_slug"])
                .body("body", BodyInput::Editor)
                .conflict("roadmap_slug", "into")
                .conflict("body", "roadmap_slug")
                .conflict("no-edit", "roadmap_slug")
                .requires("body", "into")
                .requires("no-edit", "into")
                .command(CommandHint::default().path(&["promote"]).about(
                    "With `--roadmap-slug`, the task becomes a new roadmap whose one phase \
                     it is, and its file is deleted. With `--into`, it becomes a trailing \
                     phase of an existing roadmap — its body from `--body`, piped stdin or \
                     the editor, else the task's — and the task is marked done. Pass exactly \
                     one of them; the body is read only with `--into`.",
                )),
        },
        Op {
            name: "tree.show",
            summary: "A project's roadmaps, phases and tasks as a tree",
            required: &["project"],
            properties: json!({
                "project": project_property("Project to show the tree for"),
                "active": described(
                    boolean(),
                    "Show only active work: in-progress, needs-review, and reviewed phases \
                     and tasks (roadmaps with no active phase are left out)"
                )
            }),
            output: object_with(&["name", "kind", "children"]),
            mutates: false,
            hints: command(&[]).command(CommandHint::default().path(&["tree"]).about(
                "Roadmaps with their phases, then tasks, each with its status. \
                 `--format json` gives every node its `ref` and `review_ref`.",
            )),
        },
    ]
    .into_iter()
    .map(spec)
    .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoadmapCreateInput {
    project: String,
    slug: String,
    title: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowInput {
    project: String,
    slug: String,
    #[serde(default)]
    no_body: bool,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoadmapUpdateInput {
    project: String,
    slug: String,
    title: Option<String>,
    priority: Option<String>,
    #[serde(default)]
    clear_priority: bool,
    tags: Option<Vec<String>>,
    #[serde(default)]
    add_tag: Vec<String>,
    #[serde(default)]
    remove_tag: Vec<String>,
    body: Option<String>,
    #[serde(default)]
    clear_body: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoadmapListInput {
    project: String,
    #[serde(default)]
    archived: bool,
    sort: Option<String>,
    priority: Option<String>,
    #[serde(default)]
    tag: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverviewInput {
    project: Option<String>,
    #[serde(default)]
    all: bool,
    #[serde(default)]
    tag: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DependInput {
    project: String,
    slug: String,
    on: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForceInput {
    project: String,
    slug: String,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlugInput {
    project: String,
    slug: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectInput {
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitInput {
    project: String,
    slug: String,
    phases: Vec<String>,
    into: String,
    title: String,
    #[serde(default)]
    depends_on: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseCreateInput {
    project: String,
    roadmap: String,
    slug: String,
    title: Option<String>,
    number: Option<u32>,
    tags: Option<Vec<String>>,
    difficulty: Option<String>,
    model: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseUpdateInput {
    project: String,
    roadmap: String,
    stem: String,
    expected_estimate_snapshot: Option<String>,
    status: Option<String>,
    title: Option<String>,
    tags: Option<Vec<String>>,
    #[serde(default)]
    add_tag: Vec<String>,
    #[serde(default)]
    remove_tag: Vec<String>,
    difficulty: Option<String>,
    #[serde(default)]
    clear_difficulty: bool,
    model: Option<String>,
    #[serde(default)]
    clear_model: bool,
    body: Option<String>,
    #[serde(default)]
    clear_body: bool,
    reason: Option<String>,
    #[serde(default)]
    clear_reason: bool,
    commit: Option<String>,
    start_commit: Option<String>,
    source: Option<String>,
    base: Option<String>,
    expected_head: Option<String>,
    expected_branch: Option<String>,
    #[serde(default)]
    no_code: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseListInput {
    project: String,
    roadmap: String,
    #[serde(default)]
    active: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseShowInput {
    project: String,
    roadmap: String,
    stem: String,
    #[serde(default)]
    no_body: bool,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseRenumberInput {
    project: String,
    roadmap: String,
    stem: Option<String>,
    to: Option<u32>,
    order: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseSplitInput {
    project: String,
    roadmap: String,
    stem: String,
    slug: String,
    title: String,
    body: Option<String>,
    source_body: Option<String>,
    #[serde(default)]
    before: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordsInput {
    project: String,
    #[serde(default)]
    lenient: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StampInput {
    project: String,
    roadmap: String,
    stem: String,
    sha: String,
    branch: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromoteInput {
    project: String,
    task_slug: String,
    roadmap_slug: Option<String>,
    into: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseInput {
    project: String,
    roadmap: String,
    stem: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoadmapInput {
    project: String,
    roadmap: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeInput {
    project: String,
    #[serde(default)]
    active: bool,
}

/// `err` as the operation's error: a core error as the kit reports it, one
/// of this crate's refusals under its `roadmaps.*` code.
fn core(err: impl Into<Error>) -> ExtensionError {
    err.into().into_extension_error()
}

/// Phase `stem` as `roadmap.records` reports it: what its document says,
/// stamps included.
fn phase_record(stem: &str, doc: &rdm_core::document::Document<crate::model::Phase>) -> Value {
    let fm = &doc.frontmatter;
    let mut out = json!({
        "stem": stem,
        "number": fm.phase,
        "title": fm.title,
        "status": fm.status,
        "lifecycle": fm.status.lifecycle(),
        "body": doc.body,
    });
    if let Some(tags) = &fm.tags {
        out["tags"] = json!(tags);
    }
    for (key, value) in [
        ("review_sha", &fm.review_sha),
        ("review_branch", &fm.review_branch),
        ("commit", &fm.commit),
        ("started_head", &fm.started_head),
        ("blocked_reason", &fm.blocked_reason),
    ] {
        if let Some(value) = value {
            out[key] = json!(value);
        }
    }
    if let Some(completed) = &fm.completed {
        out["completed"] = json!(completed);
    }
    if let Some(difficulty) = &fm.difficulty {
        out["difficulty"] = json!(difficulty);
    }
    if let Some(model) = &fm.model {
        out["model"] = json!(model);
    }
    out
}

/// Every active roadmap of `project`, in listing order, each with its
/// computed status and its phases in phase order. Strict, it fails with the
/// first error met — the listing's, then each roadmap's phases' — as the
/// listing and the phases' readers raise it; `lenient`, a roadmap whose
/// phases do not read is kept with `phases: null`.
fn roadmap_records(
    store: &HostStore<'_>,
    project: &str,
    lenient: bool,
) -> Result<Value, ExtensionError> {
    let mut records = Vec::new();
    for doc in crate::io::list_roadmaps(store, project).map_err(core)? {
        let fm = &doc.frontmatter;
        let phases = match crate::io::list_phases(store, project, &fm.roadmap) {
            Ok(phases) => Some(phases),
            Err(_) if lenient => None,
            Err(err) => return Err(core(err)),
        };
        let statuses: Vec<crate::model::PhaseStatus> = phases
            .iter()
            .flatten()
            .map(|(_, phase)| phase.frontmatter.status)
            .collect();
        let mut out = json!({
            "slug": fm.roadmap,
            "title": fm.title,
            "body": doc.body,
            "status": crate::ops::roadmap::computed_status(&statuses).as_str(),
            "phases": phases.map(|phases| {
                phases
                    .iter()
                    .map(|(stem, phase)| phase_record(stem, phase))
                    .collect::<Vec<_>>()
            }),
        });
        if let Some(priority) = &fm.priority {
            out["priority"] = json!(priority);
        }
        if let Some(tags) = &fm.tags {
            out["tags"] = json!(tags);
        }
        if let Some(dependencies) = &fm.dependencies {
            out["dependencies"] = json!(dependencies);
        }
        records.push(out);
    }
    Ok(Value::Array(records))
}

/// `roadmap.promote`: a task promoted to a new roadmap (`roadmap_slug`), or
/// consolidated into an existing one (`into`) as a phase.
fn promote_op(raw: Value, store: &mut HostStore<'_>) -> Result<Value, ExtensionError> {
    let PromoteInput {
        project,
        task_slug,
        roadmap_slug,
        into,
        body,
    } = KIT.input(raw)?;
    match (roadmap_slug, into) {
        (Some(new_roadmap), None) => {
            if body.is_some() {
                return Err(
                    KIT.invalid_input("body only applies to into; omit it with roadmap_slug")
                );
            }
            let doc = promote::promote_task(store, &project, &task_slug, &new_roadmap)
                .map_err(Error::into_extension_error)?;
            // The new roadmap as `roadmap show` prints it, with its one
            // phase: the task, under the task's slug.
            roadmap_now(store, &project, &doc.frontmatter.roadmap)
        }
        (None, Some(existing)) => {
            let (phase, _) =
                promote::consolidate_task(store, &project, &task_slug, &existing, body.as_deref())
                    .map_err(Error::into_extension_error)?;
            let stem = crate::ops::phase::phase_stem(&task_slug);
            // The task as its owner reports it, after the fold.
            let task = rdm_extkit::items::Calls::call(
                store,
                "task.get",
                json!({ "project": project, "slug": task_slug }),
            )?;
            Ok(json!({
                "phase": KIT.output(json::phase_to_json(&project, &stem, &phase, &existing, None, None, None))?,
                "task": task,
            }))
        }
        _ => Err(KIT.invalid_input(
            "pass exactly one of roadmap_slug (a new roadmap) or into (an existing one)",
        )),
    }
}

/// Roadmap `slug` as `roadmap show` prints it.
fn roadmap_now(store: &HostStore<'_>, project: &str, slug: &str) -> Result<Value, ExtensionError> {
    KIT.output(crate::ops::roadmap::roadmap_view(store, project, slug, None, false).map_err(core)?)
}

/// Roadmap `slug` as `roadmap.get` returns it: its own document, as
/// `roadmap show` prints it without the fields read from its phases
/// (`phases`, `total_phases`, `done_phases`, `progress`). Only `roadmap.md`
/// is read.
fn roadmap_alone(
    store: &HostStore<'_>,
    project: &str,
    slug: &str,
) -> Result<Value, ExtensionError> {
    let doc = crate::io::load_roadmap(store, project, slug).map_err(core)?;
    let mut roadmap = KIT.output(json::roadmap_to_json(&doc, &[], None))?;
    if let Some(fields) = roadmap.as_object_mut() {
        for read_from_phases in ["phases", "total_phases", "done_phases", "progress"] {
            fields.remove(read_from_phases);
        }
    }
    Ok(roadmap)
}

/// Phase `stem` of roadmap `roadmap`.
fn phase_doc(roadmap: &str, stem: &str) -> DocRef {
    DocRef::new("phase", format!("{roadmap}/{stem}"))
}

/// The documents whose last changes are roadmap `slug`'s: its own, then its
/// phases', in the order of `stems`.
fn roadmap_docs<'a>(slug: &str, stems: impl IntoIterator<Item = &'a str>) -> Vec<DocRef> {
    let mut docs = vec![DocRef::new("roadmap", slug)];
    docs.extend(stems.into_iter().map(|stem| phase_doc(slug, stem)));
    docs
}

/// The roadmaps `query` selects in `project`, as `roadmap list` prints them,
/// each with its last change.
fn summaries(
    store: &mut HostStore<'_>,
    project: &str,
    query: &RoadmapQuery,
) -> Result<Vec<Value>, ExtensionError> {
    let entries = crate::ops::roadmap::roadmaps_with_phases(store, project, query)
        .map_err(|failure| core(*failure.error))?;
    // One host call for the whole list.
    let docs: Vec<DocRef> = entries
        .iter()
        .flat_map(|(doc, phases)| {
            let stems = phases.iter().map(|(stem, _)| stem.as_str());
            roadmap_docs(&doc.frontmatter.roadmap, stems)
        })
        .collect();
    let mut changes = KIT.last_changed(store.host(), project, &docs).into_iter();
    entries
        .iter()
        .map(|(doc, phases)| {
            let mut summary = KIT.output(json::roadmap_summary_to_json(doc, phases))?;
            LastChanged::newest(changes.by_ref().take(1 + phases.len())).insert_into(&mut summary);
            Ok(summary)
        })
        .collect()
}

/// Adds to `shown`, roadmap `slug` as `roadmap show` prints it, each phase's
/// last change, and the newest of those and its own document's as its own.
fn show_last_changed(store: &mut HostStore<'_>, project: &str, slug: &str, shown: &mut Value) {
    let phases = shown["phases"].as_array().into_iter().flatten();
    let docs = roadmap_docs(slug, phases.filter_map(|phase| phase["stem"].as_str()));
    let changes = KIT.last_changed(store.host(), project, &docs);
    if let Some(phases) = shown["phases"].as_array_mut() {
        for (phase, change) in phases.iter_mut().zip(changes.iter().skip(1)) {
            change.insert_into(phase);
        }
    }
    LastChanged::newest(changes).insert_into(shown);
}

/// The phase as `phase update` leaves it.
fn updated(
    project: &str,
    stem: &str,
    doc: &rdm_core::document::Document<crate::model::Phase>,
    roadmap: &str,
) -> Result<Value, ExtensionError> {
    Ok(json!({
        "phase": KIT.output(json::phase_to_json(project, stem, doc, roadmap, None, None, None))?,
    }))
}

/// `phase.renumber`: what `rdm phase renumber` writes — `stem` moved `to` a
/// position, or the whole `order` — returning the phases in their new
/// order. Every identifier is resolved (a number names its current holder)
/// before anything is written.
fn phase_renumber(raw: Value, store: &mut HostStore<'_>) -> Result<Value, ExtensionError> {
    use crate::ops::reorder::{Renumber, renumber_phases};
    let PhaseRenumberInput {
        project,
        roadmap,
        stem,
        to,
        order,
    } = KIT.input(raw)?;
    let resolve = |store: &HostStore<'_>, id: &str| {
        crate::io::resolve_phase_stem(store, &project, &roadmap, id).map_err(core)
    };
    let phases = match (stem, to, order) {
        (Some(stem), Some(to), None) => {
            let stem = resolve(store, &stem)?;
            renumber_phases(store, &project, &roadmap, Renumber::To { stem: &stem, to })
        }
        (None, None, Some(order)) => {
            let order = order
                .iter()
                .map(|id| resolve(store, id))
                .collect::<Result<Vec<_>, _>>()?;
            renumber_phases(store, &project, &roadmap, Renumber::Order(&order))
        }
        _ => return Err(KIT.invalid_input("pass stem with to, or order")),
    }
    .map_err(core)?;
    KIT.output(
        phases
            .iter()
            .map(|(stem, doc)| json::phase_summary_to_json(&roadmap, stem, doc))
            .collect::<Vec<_>>(),
    )
}

/// `phase.update`: what `rdm phase update` writes, with the stamp, source
/// binding, start commit and gate read from the workspace and the
/// `gate.override` context entry.
#[allow(clippy::too_many_lines)]
fn phase_update(raw: Value, store: &mut HostStore<'_>) -> Result<Value, ExtensionError> {
    use crate::model::PhaseStatus;
    use rdm_core::ops::ReasonUpdate;
    use rdm_core::ops::status_write::{SourceBinding, StatusWriteRequest};
    use rdm_extkit::status;

    let PhaseUpdateInput {
        project,
        roadmap,
        stem,
        expected_estimate_snapshot,
        status: status_raw,
        title,
        tags,
        add_tag,
        remove_tag,
        difficulty,
        clear_difficulty,
        model,
        clear_model,
        body,
        clear_body,
        reason,
        clear_reason,
        commit,
        start_commit,
        source,
        base,
        expected_head,
        expected_branch,
        no_code,
    } = KIT.input(raw)?;
    if tags.is_some() && (!add_tag.is_empty() || !remove_tag.is_empty()) {
        return Err(KIT.invalid_input(
            "tags replaces the whole list; it cannot be combined with add_tag or remove_tag",
        ));
    }
    let status_value = KIT.parse::<PhaseStatus>(status_raw)?;
    if commit.is_some() && !matches!(status_value, Some(s) if s.is_terminal()) {
        return Err(KIT.invalid_input("commit can only be used with status done or wont-fix"));
    }
    let reviewed = status_value == Some(PhaseStatus::Reviewed);
    status::refuse_override_unless_reviewed(KIT, store.host_ref(), reviewed)?;
    let difficulty = KIT.parse::<Difficulty>(difficulty)?;
    let stem = crate::io::resolve_phase_stem(store, &project, &roadmap, &stem).map_err(core)?;
    if let Some(snapshot) = expected_estimate_snapshot {
        // A conditional estimate writes only the difficulty and body, so
        // every other field is refused beside it, as the command's flag
        // conflicts.
        let given = [
            ("status", status_value.is_some()),
            ("title", title.is_some()),
            ("tags", tags.is_some()),
            ("add_tag", !add_tag.is_empty()),
            ("remove_tag", !remove_tag.is_empty()),
            ("clear_difficulty", clear_difficulty),
            ("model", model.is_some()),
            ("clear_model", clear_model),
            ("clear_body", clear_body),
            ("reason", reason.is_some()),
            ("clear_reason", clear_reason),
            ("commit", commit.is_some()),
            ("start_commit", start_commit.is_some()),
        ];
        if let Some((name, _)) = given.iter().find(|(_, given)| *given) {
            return Err(KIT.invalid_input(format!(
                "expected_estimate_snapshot cannot be combined with {name}"
            )));
        }
        let difficulty = difficulty
            .ok_or_else(|| KIT.invalid_input("conditional estimate requires difficulty"))?;
        let body = BodyUpdate::from_args(body, false).map_err(core)?;
        let doc = crate::ops::phase::apply_unset_phase_estimate(
            store, &project, &roadmap, &stem, &snapshot, difficulty, body,
        )
        .map_err(core)?;
        return updated(&project, &stem, &doc, &roadmap);
    }
    let body = BodyUpdate::from_args(body, clear_body).map_err(core)?;
    let tags = TagsUpdate::from_parts(tags, add_tag, remove_tag).map_err(core)?;
    let default_branch = status::default_branch(KIT, store, &project)?;
    let item = rdm_core::item_ref::ItemRef::Phase {
        roadmap: roadmap.clone(),
        stem: stem.clone(),
    };
    let request = StatusWriteRequest {
        item: item.clone(),
        status_given: status_value.is_some(),
        needs_review: status_value == Some(PhaseStatus::NeedsReview),
        source: SourceBinding {
            path: source,
            base,
            expected_head,
            expected_branch,
            no_code,
        },
        default_branch: &default_branch,
        siblings: crate::ops::phase::sibling_stamps(store, &project, &roadmap, &stem),
    };
    rdm_core::ops::status_write::check_source_binding(&request)
        .map_err(|err| status::write_refusal(KIT, err))?;
    let recorded_started_head =
        crate::ops::phase::recorded_started_head(store, &project, &roadmap, &stem);
    let gate_enabled = status::gate_enabled(KIT, store, &project);
    let status::PreparedWrite {
        prepared,
        gate_enabled,
        observed,
    } = status::prepare_write(
        KIT,
        store,
        &project,
        &request,
        recorded_started_head,
        start_commit,
        reviewed,
        gate_enabled,
    )
    .map_err(|err| err.into_extension_error(KIT))?;
    let review_sha = prepared.review_sha;
    let review_branch = prepared.review_branch;
    let started_head = prepared.started_head;
    let warning = prepared.warning;
    // The gate decides before the single write, from the same staged state.
    let gate_override = if reviewed {
        status::reviewed_gate(KIT, store, &project, &item, gate_enabled, observed)?
    } else {
        GateOverrideUpdate::ClearOnLeavingReviewed
    };
    let title = TitleUpdate::from_args(title);
    let difficulty = DifficultyUpdate::from_args(difficulty, clear_difficulty).map_err(core)?;
    let model =
        ModelTierUpdate::from_args(KIT.parse::<ModelTier>(model)?, clear_model).map_err(core)?;
    let reason_update = ReasonUpdate::from_args(reason, clear_reason).map_err(core)?;
    let has_reason = !matches!(reason_update, ReasonUpdate::Keep);
    let mut doc = crate::ops::phase::update_phase_with_estimate_and_gate_override(
        store,
        &project,
        &roadmap,
        &stem,
        status_value,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        difficulty,
        model,
        title,
        gate_override,
    )
    .map_err(core)?;
    if has_reason {
        doc = crate::ops::phase::set_phase_blocked_reason(
            store,
            &project,
            &roadmap,
            &stem,
            reason_update,
        )
        .map_err(core)?;
    }
    // The host prints a warning as `warning: <message>`: the message is the
    // sentence alone.
    if let Some(warning) = warning {
        let message = warning.strip_prefix("warning: ").unwrap_or(&warning);
        store
            .host()
            .warn(KIT.warning("needs-review-unbound", message));
    }
    updated(&project, &stem, &doc, &roadmap)
}

impl Extension for RoadmapsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations())?;
        // Asking for documents' last changes is new in 0.1.12.
        manifest.api = VersionReq::parse("^0.1.12")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        Ok(manifest)
    }

    fn kinds(&self) -> Vec<rdm_kernel::kind::KindSpec> {
        vec![crate::kind::ROADMAP_KIND, crate::kind::PHASE_KIND]
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let output = request.output;
        let built = match request.op {
            "roadmap.show" => view::show(output),
            "roadmap.list" => view::list(output),
            "roadmap.deps" => view::deps(output),
            "roadmap.create" => view::create(output),
            "roadmap.update" => view::update(output),
            "roadmap.depend" | "roadmap.undepend" => view::dependencies(output),
            "roadmap.split" => view::split(output),
            "roadmap.delete" => view::moved(output, "deleted", "Deleted"),
            "roadmap.archive" => view::moved(output, "archived", "Archived"),
            "roadmap.unarchive" => view::moved(output, "unarchived", "Restored"),
            "phase.show" => view::phase_show(output),
            "phase.list" | "phase.renumber" => view::phase_list(output),
            "phase.history" => view::phase_history(output),
            "phase.create" => view::phase_create(output),
            "phase.update" => view::phase_update(output),
            "phase.remove" => view::phase_remove(output),
            "phase.split" => view::phase_split(output),
            "roadmap.overview" => view::overview(output),
            "phase.next" => view::next(output),
            "roadmap.promote" => view::promote(output),
            "tree.show" => view::tree(output),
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
        let mut store = HostStore::new(host);
        match op {
            "roadmap.create" => {
                let RoadmapCreateInput {
                    project,
                    slug,
                    title,
                    priority,
                    tags,
                    body,
                } = KIT.input(raw)?;
                let priority = KIT.parse::<Priority>(priority)?;
                let title = title.as_deref().unwrap_or(&slug);
                let doc = crate::ops::roadmap::create_roadmap(
                    &mut store,
                    CreateRoadmap {
                        project: &project,
                        slug: &slug,
                        title,
                        body: body.as_deref(),
                        priority,
                        tags,
                    },
                )
                .map_err(core)?;
                KIT.output(json::roadmap_to_json(&doc, &[], None))
            }
            "roadmap.show" => {
                let ShowInput {
                    project,
                    slug,
                    no_body,
                    at,
                } = KIT.input(raw)?;
                let mut shown = KIT.output(
                    crate::ops::roadmap::roadmap_view(
                        &store,
                        &project,
                        &slug,
                        at.as_deref(),
                        no_body,
                    )
                    .map_err(core)?,
                )?;
                show_last_changed(&mut store, &project, &slug, &mut shown);
                let doc = DocRef::new("roadmap", slug);
                KIT.with_contributed(store.host_ref(), &project, &doc, shown)
            }
            "roadmap.get" => {
                let SlugInput { project, slug } = KIT.input(raw)?;
                roadmap_alone(&store, &project, &slug)
            }
            "roadmap.update" => {
                let RoadmapUpdateInput {
                    project,
                    slug,
                    title,
                    priority,
                    clear_priority,
                    tags,
                    add_tag,
                    remove_tag,
                    body,
                    clear_body,
                } = KIT.input(raw)?;
                if tags.is_some() && (!add_tag.is_empty() || !remove_tag.is_empty()) {
                    return Err(KIT.invalid_input(
                        "tags replaces the whole list; it cannot be combined with add_tag or \
                         remove_tag",
                    ));
                }
                let title = TitleUpdate::from_args(title);
                let body = BodyUpdate::from_args(body, clear_body).map_err(core)?;
                let priority =
                    PriorityUpdate::from_args(KIT.parse::<Priority>(priority)?, clear_priority)
                        .map_err(core)?;
                let tags = TagsUpdate::from_parts(tags, add_tag, remove_tag).map_err(core)?;
                crate::ops::roadmap::update_roadmap(
                    &mut store, &project, &slug, body, priority, tags, title,
                )
                .map_err(core)?;
                roadmap_now(&store, &project, &slug)
            }
            "roadmap.list" => {
                let RoadmapListInput {
                    project,
                    archived,
                    sort,
                    priority,
                    tag,
                } = KIT.input(raw)?;
                if archived && (sort.is_some() || priority.is_some()) {
                    return Err(
                        KIT.invalid_input("sort and priority are not supported with archived")
                    );
                }
                let query = RoadmapQuery {
                    archived,
                    sort: KIT.parse::<RoadmapSort>(sort)?,
                    priority: KIT.parse::<Priority>(priority)?,
                    tags: tag,
                };
                Ok(Value::Array(summaries(&mut store, &project, &query)?))
            }
            "roadmap.overview" => {
                let OverviewInput { project, all, tag } = KIT.input(raw)?;
                let projects = if all {
                    rdm_core::ops::project::list_projects(&store).map_err(core)?
                } else {
                    vec![project.ok_or_else(|| {
                        KIT.invalid_input("pass project, or all to list every project")
                    })?]
                };
                let query = RoadmapQuery {
                    tags: tag,
                    ..RoadmapQuery::default()
                };
                // Each entry names its project, so a listing of several
                // says where each roadmap is.
                let mut out = Vec::new();
                for project in &projects {
                    for mut entry in summaries(&mut store, project, &query)? {
                        if let Some(fields) = entry.as_object_mut() {
                            fields.insert("project".to_string(), json!(project));
                        }
                        out.push(entry);
                    }
                }
                Ok(Value::Array(out))
            }
            "roadmap.depend" | "roadmap.undepend" => {
                let DependInput { project, slug, on } = KIT.input(raw)?;
                if op == "roadmap.depend" {
                    crate::ops::roadmap::add_dependency(&mut store, &project, &slug, &on)
                } else {
                    crate::ops::roadmap::remove_dependency(&mut store, &project, &slug, &on)
                }
                .map_err(core)?;
                roadmap_now(&store, &project, &slug)
            }
            "roadmap.delete" => {
                let ForceInput {
                    project,
                    slug,
                    force,
                } = KIT.input(raw)?;
                if !force {
                    return Err(KIT.invalid_input(format!(
                        "deleting a roadmap is irreversible — pass force to confirm deletion of \
                         '{slug}'"
                    )));
                }
                crate::ops::roadmap::delete_roadmap(&mut store, &project, &slug).map_err(core)?;
                Ok(json!({ "deleted": format!("roadmap/{slug}") }))
            }
            "roadmap.split" => {
                let SplitInput {
                    project,
                    slug,
                    phases,
                    into,
                    title,
                    depends_on,
                } = KIT.input(raw)?;
                let stems = phases
                    .iter()
                    .map(|p| crate::io::resolve_phase_stem(&store, &project, &slug, p))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(core)?;
                let dep = depends_on.then_some(slug.as_str());
                crate::ops::roadmap::split_roadmap(
                    &mut store, &project, &slug, &into, &title, &stems, dep,
                )
                .map_err(core)?;
                roadmap_now(&store, &project, &into)
            }
            "roadmap.archive" => {
                let ForceInput {
                    project,
                    slug,
                    force,
                } = KIT.input(raw)?;
                let kinds = store.host_ref().kinds().clone();
                crate::ops::roadmap::archive_roadmap(&kinds, &mut store, &project, &slug, force)
                    .map_err(core)?;
                Ok(json!({ "archived": format!("roadmap/{slug}") }))
            }
            "roadmap.unarchive" => {
                let SlugInput { project, slug } = KIT.input(raw)?;
                let kinds = store.host_ref().kinds().clone();
                crate::ops::roadmap::unarchive_roadmap(&kinds, &mut store, &project, &slug)
                    .map_err(core)?;
                Ok(json!({ "unarchived": format!("roadmap/{slug}") }))
            }
            "roadmap.deps" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let graph =
                    crate::ops::roadmap::dependency_graph(&store, &project).map_err(core)?;
                Ok(Value::Array(
                    graph
                        .into_iter()
                        .map(|(slug, depends_on)| json!({ "slug": slug, "depends_on": depends_on }))
                        .collect(),
                ))
            }
            "phase.create" => {
                let PhaseCreateInput {
                    project,
                    roadmap,
                    slug,
                    title,
                    number,
                    tags,
                    difficulty,
                    model,
                    body,
                } = KIT.input(raw)?;
                let title = title.as_deref().unwrap_or(&slug);
                let difficulty =
                    DifficultyUpdate::from_args(KIT.parse::<Difficulty>(difficulty)?, false)
                        .map_err(core)?;
                let model = ModelTierUpdate::from_args(KIT.parse::<ModelTier>(model)?, false)
                    .map_err(core)?;
                let kinds = store.host_ref().kinds().clone();
                let doc = crate::ops::phase::create_phase(
                    &kinds,
                    &mut store,
                    CreatePhase {
                        project: &project,
                        roadmap: &roadmap,
                        slug: &slug,
                        title,
                        number,
                        body: body.as_deref(),
                        tags,
                        difficulty,
                        model,
                    },
                )
                .map_err(core)?;
                let stem = crate::ops::phase::phase_stem(&slug);
                KIT.output(json::phase_to_json(
                    &project, &stem, &doc, &roadmap, None, None, None,
                ))
            }
            "phase.update" => phase_update(raw, &mut store),
            "phase.list" => {
                let PhaseListInput {
                    project,
                    roadmap,
                    active,
                } = KIT.input(raw)?;
                let phases = crate::ops::phase::filter_phases(
                    crate::io::list_phases(&store, &project, &roadmap).map_err(core)?,
                    &PhaseFilter { active },
                );
                let docs: Vec<DocRef> = phases
                    .iter()
                    .map(|(stem, _)| phase_doc(&roadmap, stem))
                    .collect();
                let changes = KIT.last_changed(store.host(), &project, &docs);
                phases
                    .iter()
                    .zip(changes)
                    .map(|((stem, doc), change)| {
                        let phase = json::phase_summary_to_json(&roadmap, stem, doc);
                        let mut phase = KIT.output(phase)?;
                        change.insert_into(&mut phase);
                        Ok(phase)
                    })
                    .collect()
            }
            "phase.show" => {
                let PhaseShowInput {
                    project,
                    roadmap,
                    stem,
                    no_body,
                    at,
                } = KIT.input(raw)?;
                let mut shown = crate::ops::phase::phase_view(
                    &mut store,
                    &project,
                    &roadmap,
                    &stem,
                    at.as_deref(),
                    no_body,
                )
                .map_err(core)?;
                // The input may name the phase by its number.
                let stem = shown["stem"].as_str().unwrap_or(&stem);
                let docs = [phase_doc(&roadmap, stem)];
                for change in KIT.last_changed(store.host(), &project, &docs) {
                    change.insert_into(&mut shown);
                }
                let [doc] = docs;
                KIT.with_contributed(store.host_ref(), &project, &doc, shown)
            }
            "phase.get" => {
                let PhaseInput {
                    project,
                    roadmap,
                    stem,
                } = KIT.input(raw)?;
                // A number is resolved against the roadmap's phases; a stem
                // reads the phase alone.
                let stem = crate::io::resolve_phase_stem(&store, &project, &roadmap, &stem)
                    .map_err(core)?;
                let doc = crate::io::load_phase(&store, &project, &roadmap, &stem).map_err(core)?;
                KIT.output(json::phase_to_json(
                    &project, &stem, &doc, &roadmap, None, None, None,
                ))
            }
            "phase.history" => {
                let PhaseInput {
                    project,
                    roadmap,
                    stem,
                } = KIT.input(raw)?;
                let stem = crate::ops::phase::resolve_phase_stem_or_archived(
                    &store, &project, &roadmap, &stem,
                )
                .map_err(core)?;
                let doc = rdm_core::item_ref::ItemRef::Phase { roadmap, stem }.doc_ref();
                let history = rdm_core::ops::history::history::<crate::model::Phase>(
                    store.host_ref().kinds(),
                    &store,
                    &project,
                    &doc,
                )
                .map_err(core)?;
                KIT.output(
                    history
                        .iter()
                        .map(rdm_core::json::history_entry_to_json)
                        .collect::<Vec<_>>(),
                )
            }
            "phase.remove" => {
                let PhaseInput {
                    project,
                    roadmap,
                    stem,
                } = KIT.input(raw)?;
                let stem = crate::io::resolve_phase_stem(&store, &project, &roadmap, &stem)
                    .map_err(core)?;
                crate::ops::phase::remove_phase(&mut store, &project, &roadmap, &stem)
                    .map_err(core)?;
                Ok(json!({ "removed": format!("phase/{roadmap}/{stem}") }))
            }
            "phase.renumber" => phase_renumber(raw, &mut store),
            "phase.split" => {
                let PhaseSplitInput {
                    project,
                    roadmap,
                    stem,
                    slug,
                    title,
                    body,
                    source_body,
                    before,
                } = KIT.input(raw)?;
                let source = crate::io::resolve_phase_stem(&store, &project, &roadmap, &stem)
                    .map_err(core)?;
                let source_body = BodyUpdate::from_args(source_body, false).map_err(core)?;
                let kinds = store.host_ref().kinds().clone();
                let doc = crate::ops::reorder::split_phase(
                    &kinds,
                    &mut store,
                    crate::ops::reorder::SplitPhase {
                        project: &project,
                        roadmap: &roadmap,
                        source: &source,
                        slug: &slug,
                        title: &title,
                        body: body.as_deref(),
                        source_body,
                        before,
                    },
                )
                .map_err(core)?;
                let stem = crate::ops::phase::phase_stem(&slug);
                KIT.output(json::phase_to_json(
                    &project, &stem, &doc, &roadmap, None, None, None,
                ))
            }
            "phase.next" => {
                let RoadmapInput { project, roadmap } = KIT.input(raw)?;
                KIT.output(
                    crate::ops::next::next_actionable(&store, &project, &roadmap).map_err(core)?,
                )
            }
            "roadmap.records" => {
                let RecordsInput { project, lenient } = KIT.input(raw)?;
                roadmap_records(&store, &project, lenient)
            }
            "phase.stamp-review" => {
                let StampInput {
                    project,
                    roadmap,
                    stem,
                    sha,
                    branch,
                } = KIT.input(raw)?;
                let doc = crate::ops::phase::update_phase(
                    &mut store,
                    &project,
                    &roadmap,
                    &stem,
                    Some(crate::model::PhaseStatus::NeedsReview),
                    TagsUpdate::Keep,
                    BodyUpdate::Keep,
                    None,
                    Some(sha),
                    branch,
                    None,
                    TitleUpdate::Keep,
                )
                .map_err(core)?;
                KIT.output(json::phase_to_json(
                    &project, &stem, &doc, &roadmap, None, None, None,
                ))
            }
            "roadmap.promote" => promote_op(raw, &mut store),
            "tree.show" => {
                let TreeInput { project, active } = KIT.input(raw)?;
                // A missing project is this extension's to report, before
                // any task is read.
                if !rdm_kernel::store::Store::exists(
                    &store,
                    &rdm_core::paths::project_md_path(&project),
                ) {
                    return Err(core(rdm_core::error::Error::ProjectNotFound(project)));
                }
                // The task leaves come through the host's `task.list`,
                // whoever serves tasks; a host without it lists none.
                let tasks =
                    rdm_extkit::items::PlanItems::new(&mut store).task_leaves(&project, active)?;
                KIT.output(
                    crate::tree::build_tree(
                        &store,
                        &project,
                        &crate::tree::TreeFilter { active },
                        &tasks,
                    )
                    .map_err(core)?,
                )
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
            .extension(Box::new(RoadmapsExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in operations() {
            assert_eq!(
                host.operation(&op.name).map(|(ext, _)| ext),
                Some("roadmaps")
            );
        }
        // The eleven roadmap commands shape as `rdm roadmap <verb>`, the
        // eight phase commands as `rdm phase <verb>` and four more as
        // top-level verbs, each described through the shared vocabulary;
        // the operations other extensions call are no command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        for op in [
            "roadmap.create",
            "roadmap.show",
            "roadmap.update",
            "roadmap.list",
            "roadmap.depend",
            "roadmap.undepend",
            "roadmap.deps",
            "roadmap.delete",
            "roadmap.split",
            "roadmap.archive",
            "roadmap.unarchive",
            "phase.create",
            "phase.list",
            "phase.show",
            "phase.history",
            "phase.update",
            "phase.remove",
            "phase.renumber",
            "phase.split",
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            let (group, verb) = op.split_once('.').unwrap();
            assert_eq!(shape.path, [group, verb]);
            assert_eq!(shape.project.as_deref(), Some("project"), "{op}");
            assert!(spec.view, "{op}");
        }
        for (op, verb) in [
            ("tree.show", "tree"),
            ("phase.next", "next"),
            ("roadmap.overview", "list"),
            ("roadmap.promote", "promote"),
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            assert_eq!(shape.path, [verb]);
            assert_eq!(shape.project.as_deref(), Some("project"), "{op}");
            assert!(spec.view, "{op}");
        }
        // `rdm list --all` needs no project, so none is required.
        let (_, overview) = host.operation("roadmap.overview").unwrap();
        assert!(
            overview.input.get("required").is_none_or(|required| {
                !required.as_array().unwrap().contains(&json!("project"))
            })
        );
        for op in operations().iter().filter(|op| {
            [
                "roadmap.get",
                "roadmap.records",
                "phase.get",
                "phase.stamp-review",
            ]
            .contains(&op.name.as_str())
        }) {
            let (_, spec) = host.operation(&op.name).unwrap();
            assert!(spec.hints.command.is_none(), "{}", op.name);
            assert!(!spec.view, "{}", op.name);
        }
    }

    #[test]
    fn roadmap_deps_lists_each_roadmap_with_dependencies_in_listing_order() {
        use rdm_extkit::test_support::seed::{SeedRoadmap, seed_roadmap};
        use rdm_kernel::store::MemoryStore;

        let mut store = MemoryStore::new();
        rdm_core::ops::project::create_project(&mut store, "p", "P").unwrap();
        for slug in ["a", "b", "c"] {
            seed_roadmap(
                &mut store,
                SeedRoadmap {
                    project: "p",
                    slug,
                    title: slug,
                    body: None,
                    priority: None,
                    tags: None,
                },
            )
            .unwrap();
        }
        crate::ops::roadmap::add_dependency(&mut store, "p", "c", "a").unwrap();
        crate::ops::roadmap::add_dependency(&mut store, "p", "c", "b").unwrap();
        crate::ops::roadmap::add_dependency(&mut store, "p", "b", "a").unwrap();
        let mut host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(RoadmapsExtension::new()))
            .build();
        let context = rdm_host::CallContext::new(None);
        let deps = |host: &mut rdm_host::ExtensionHost<'_>, store: &mut MemoryStore| {
            host.call(
                rdm_host::Ports::new(store, &context),
                "roadmap.deps",
                json!({ "project": "p" }),
            )
            .unwrap()
            .output
        };
        assert_eq!(
            deps(&mut host, &mut store),
            json!([
                { "slug": "b", "depends_on": ["a"] },
                { "slug": "c", "depends_on": ["a", "b"] }
            ])
        );
        let mut empty = MemoryStore::new();
        rdm_core::ops::project::create_project(&mut empty, "p", "P").unwrap();
        assert_eq!(deps(&mut host, &mut empty), json!([]));
    }
}
