# Core-enforced gates

Canonical for rdm's **write-time** gates: rules rdm enforces at the moment a
status is written, rather than rules a prose instruction asks an agent to
follow.

Today there is exactly one: the **`reviewed` transition gate**.

## Where the gate lives

The gate is the built-in **`gates` extension**, the `rdm-ext-gates` crate. The
`rdm` binary compiles it in behind its default `ext-gates` cargo feature. The
crate holds the rule (`check_reviewed_gate`), the decision a write stamps
(`decide`), the refusals (`rdm_ext_gates::Error`), and the `ReviewedGate` a
write is evaluated against. Every surface reaches the same function, in one of
three ways:

- **The `gate.check` operation.** It is read-only. `phase.update` and
  `task.update` call it through the host with the worktree observation they
  took before the write, and stamp its decision in their single write. No
  extension crate links another.
- **A `validate` subscription on `phase` and `task`** (§ "The validate
  backstop"). It is the fail-closed check for any changeset run through the
  extension host that moves an existing phase or task into `reviewed`,
  whoever wrote it.
- **Direct calls by the adapter that does not run through the host.**
  rdm-server's `PATCH` handlers call `rdm_ext_gates::decide`, joined to a
  host (the server's `reviewing_host`), because the gate reads its records
  through host operations. `rdm phase update`/`rdm task update` are
  generated from `phase.update`/`task.update` and run them through the
  extension host, so they reach the gate through `gate.check`.

On every path the gate reads plans through the plans extension's `plan.list`
and reviews through the reviews extension's `review.records`, never through
the kinds' typed views. Reviews are read once per evaluation, and only once
(a) holds; a chain link is looked up among them. A host that offers neither
operation fails the gate closed with `host.unknown-operation`.

The operator's override reaches the gate the same way on every surface: as the
`gate.override` entry of an operation's call context, with the context's actor
(`ReviewedGate::from_context`). The CLI builds that context from
`--override-gate` and the resolved actor.

Whether the gate is **enabled** stays resolved in `rdm-core` (§ "Opt-in:
`gates.reviewed`"), because the check that refuses a build without the gate
must run exactly when the extension is absent (§ "Fail closed: the implied
`gates` requirement").

## Why this is in core

This is the decision of
[rdm itself refuses `reviewed`](decisions/reviewed-is-gated-by-rdm.md). Weaker
models collapse the planner, reviewer and implementer roles inline, and prose
cannot prevent it — a skipped gate leaves no trace, and the phase completes
anyway. If rdm *refuses the terminal write* unless the review records exist, a
model that skipped a gate cannot complete the phase without forging a review,
and the trail shows exactly what happened.

The same move pulled three invariants `.claude/workflows/lib/dispatch-phase.mjs`
enforced fail-closed in JS — the verify gate, the worktree-clean assertion, and
"no `Done:` from the engine" — into nextest-covered Rust that every host
inherits, rather than only the Claude lane. Since `agent-orchestrated-dispatch`
phase 7 retired that engine, the Rust enforcement is the *only* one left: core
now owns those semantics outright rather than mirroring a JS reference.

## The three preconditions

`rdm phase update --status reviewed` and `rdm task update --status reviewed`
refuse unless all three hold:

| | Precondition | Refusal |
|---|---|---|
| (a) | An `approved` implementation plan `implements` this item | `Error::GateNoApprovedPlan` |
| (b) | A `submitted` or `addressed` `change/` review with verdict `approve` records `implements` pointing at that plan, and matches the observed checkout's HEAD. If that review is a follow-up (it records `follows`), its whole chain must hold | `Error::GateNoApprovedChangeReview` (none exists) / `Error::GateStaleChangeReview` (one exists at a different HEAD) / `Error::GateFollowUpChain` (a follow-up is at HEAD but its chain is broken) |
| (c) | The item's worktree, if `rdm worktree` knows one, has a clean `git status --porcelain` | `Error::GateWorktreeDirty` |

Each refusal names the missing record **and** the command that would create it.

### The evaluation order is fixed

(a) → (b) → (c), always, so the first failure reported is the most specific one
the operator can act on. Reporting (c) before (a) would tell someone to clean a
worktree when the real problem is that no plan exists. `rdm_ext_plans::ops::create_plan`
documents its own fixed order for the same reason.

A `superseded` plan is not `approved`, so (a) fails first and the operator is
told to write a new plan rather than chasing a change review on a dead one.

### What counts for (b)

A change review counts when `verdict == Approve` **and** its state is
`submitted` or `addressed` — an allowlist, not a `!= draft` denylist. A draft
never carries a verdict. `addressed` still counts: the approval stood and its
comments were worked. `dismissed` does **not**: dismissal closes a review
without it being acted on, which retracts the approval as gate evidence. The
allowlist form also fails closed, so a future `ReviewState` variant is
excluded until someone decides it should count. (This is a tightening. An
item already marked `reviewed` on the strength of a dismissed approval keeps
that status — the gate is write-time only — but the next `reviewed` write can
now refuse.)

**HEAD freshness applies to every observed checkout, dirty or clean.** When
the probe observes a checkout at all, the approving review's recorded head
must equal that checkout's HEAD; a checkout whose HEAD cannot be read matches
nothing. The comparison is skipped only when *nothing* was observed: no probe
was supplied, the probe errored, or rdm manages no worktree for the item.

Decoupling that check from cleanliness moves only **which** refusal is
reported, never which writes are accepted: every observed-but-not-clean
checkout already fails (c). What it buys is that the documented (a) → (b) →
(c) order actually holds — a dirty worktree whose approval is stale now
surfaces the stale refusal instead of a cleanliness complaint that hides the
real cause.

An approving review that fails *only* the HEAD match is reported as
`Error::GateStaleChangeReview`, naming both abbreviated SHAs, the review id
and the re-review command — not as `GateNoApprovedChangeReview`, whose
message would tell the operator to create a review that already exists. A
dismissed approval is filtered out before the HEAD comparison, so it is never
a stale candidate; it reads as absent. The gate searches all approving
records for a matching one, so an older stale review does not hide a later
matching review.

**Which stale review is named.** When several approving reviews are stale,
the refusal names the **chain tip**: the first candidate, by plan slug then
review id, that no other stale candidate follows. A full review and the
follow-ups after it all go stale together when HEAD moves again, and their
ids can sort in any order (ids minted in the same minute order by a random
suffix), so the one to act on is picked by its position in the chain, not by
its id. Unrelated stale reviews tie-break by the first-by-id order. The
refusal offers two remedies and names the same review in both: a full
re-review of the current HEAD, or `rdm review start --on change/HEAD
--follows <that review>` to review only the commits since it.

Several approved plans can implement one item. (a) is satisfied by any of them;
(b) must find an approving review naming the **same** plan. When it finds none,
the refusal lists every candidate plan it checked (the
`Error::ReviewImplementsAmbiguous` precedent).

### Follow-up chains

A change review started with `rdm review start --follows <id>` is a
**follow-up**: it covers only the commits from the followed review's head to
its own head ([`docs/change-reviews.md`](change-reviews.md) § "Follow-up
reviews"). An approving follow-up at HEAD therefore approved a delta, not the
change, and it satisfies (b) only when the reviews behind it account for the
rest. A review that follows nothing is judged exactly as described above.

For a follow-up that passes the HEAD match (the **tip**), the gate walks
`follows` back to a review that follows nothing, the full review. With
`follower` starting as the tip, every followed link `L = follower.follows`
must hold all of these, checked in this order:

| # | Invariant on the link `L` | `FollowUpChainProblem` when violated |
|---|---|---|
| 1 | `L` is not already part of the chain | `Cycle` |
| 2 | review `L` exists | `Missing` (names `L` and `follower`) |
| 3 | `L` reviews a change and `L.implements` is the tip's plan | `WrongPlan` |
| 4 | `L.verdict` is `approve`, or `request-changes` with at least one `gating` comment | `NotApproving` for another verdict or none (names the verdict it has); `NothingToRecheck` for a `request-changes` without a gating comment |
| 5 | `L.state` is `addressed` | `NotAddressed` (names the state it has) |
| 6 | `follower.target.base` is `L.target.head` | `Discontinuous` (names `follower`, its base, and `L`'s head) |
| 7 | every `gating` comment of `L` is in the **tip's** `rechecked` | `NotRechecked` (names the missing comments' links) |

The walk then continues with `follower = L` until it reaches a review with no
`follows`. The first violation is `Error::GateFollowUpChain`, carrying the
item, the tip's id, the link's id and the problem; its message names the link
and says what to do. For a `submitted` link that is to resolve its comments
and run `rdm review update <link> --state addressed`. For a comment that was
not checked again it is a follow-up that checks it and names it with
`--rechecked`. For every other case it is a full review of the current HEAD
(`rdm review start --on change/HEAD --implements plan/<slug>`, without
`--follows`), which also serves the first two.

What the rules mean:

- **Only followed links must be `addressed`.** The tip keeps the ordinary
  rule for (b): `approve`, and `submitted` or `addressed`.
- **`addressed` carries "every comment is terminal".** Core refuses
  `--state addressed` while a comment is open (`Error::ReviewOpenComments`)
  and refuses to change a comment's status on a closed review
  (`Error::ReviewClosed`), so invariant 5 needs no separate walk over the
  comments.
- **Invariant 3 keeps a chain inside one plan.** A roadmap worktree is shared
  by sibling phases, so without it a follow-up could borrow another item's
  full review.
- **Invariants 4 and 7 let rework end in an approval.** A review that requested
  changes marks each comment that held the work back as `gating`
  ([`change-reviews.md`](change-reviews.md#gating-comments---gating---rechecked)).
  An approval may stand on it once all of them were checked again. After
  several rounds the tip names the gating comments of every review behind it,
  because a later commit can bring back what an earlier one fixed: a comment
  that only an earlier follow-up named is not enough. A `request-changes`
  review without a gating mark says nothing about what to check, so it cannot
  be followed to an approval.
- **The gate trusts what a review records.** It does not ask how a comment was
  checked again, as it does not ask how an `approve` was reached.
- **Invariant 6 is continuity.** The ranges of consecutive reviews must meet,
  with no unreviewed commit between them.
- **A link that cannot be read fails closed.** A review that cannot be read
  fails `review.records`, and so the gate, with that read's error; a link id
  that names no review is a missing link.

**Ancestry is proven once, when the follow-up is started, not at the gate.**
`rdm review start --follows` refuses unless the followed review's head is an
ancestor of the new head (`rdm_ext_reviews::change::resolve_follow_up_target`). The
gate has no source-repository access (`check_reviewed_gate` takes the host
operations it reads plans and reviews through and the writer's worktree
observation), the server and a cwd outside a project
repo run with no probe at all, and ancestry between two fixed commits cannot change
afterwards. The gate checks what a *record* can get wrong, which is
continuity. Re-proving ancestry at each evaluation would be a second read of
a value that is already authoritative, and would hold on some surfaces only.

**The search and the refusal order.** A follow-up with a broken chain does not
end the search: the gate records the first such failure (by plan slug, then
review id) and keeps looking, so a full approve at HEAD still satisfies (b)
beside a broken follow-up. When no candidate is accepted, the refusal is the
first of:

1. `Error::GateFollowUpChain`, for a follow-up that passed the HEAD match. It
   outranks the stale refusal because it is about the review that *is* at
   HEAD.
2. `Error::GateStaleChangeReview`, for an approving review at another HEAD.
3. `Error::GateNoApprovedChangeReview`.

The chain is walked whether or not a checkout was observed. With no probe
(the server, a cwd outside a project repo) every approving review is a
candidate whatever its head, and a follow-up among them still needs its chain:
a follow-up never satisfies (b) on its own on any surface.

`--override-gate` waives (a) and (b), so it waives a chain failure too; it
never waives (c). `GateDecision::Satisfied` names the tip. Phases and tasks
share `check_reviewed_gate`, so both get all of this with no per-kind code.

The gate does not check that a chain's full review covered the item's whole
range. It checks no review's base for a review that follows nothing, and that
is unchanged.

### Explicit source binding

`rdm review source --on phase/<roadmap>/<stem>` resolves the existing shared
roadmap checkout without creating one. A task can use its existing task checkout
or explicitly bind a registered shared checkout with `--source <path> --base <rev>`.
The same core selection policy and observed head feed status gates. Phase/task
updates accept `--source`, `--base`, `--expected-head`, `--expected-branch`, and
`--no-code`; explicit requests fail closed if inspection is unavailable, including
non-git builds. Default legacy no-source behavior below remains unchanged.

**A moved head is refused everywhere except a no-code report.** When the
checkout's HEAD differs from `--expected-head`, a code `review source` and
every `--source`-bound `phase update` / `task update` refuse with `HEAD moved;
restart review at the new commit` — including a status write passed
`--no-code`, because that path stamps or gates on the observed head. The one
exception is the read-only `rdm review source --no-code`: no committed range is
under review, so it exits 0 and its report carries the observed `head` plus
`headMovedFrom`, the pinned value it moved from. `headMovedFrom` is absent when
the head did not move. `--expected-branch` and the empty-range check are not
relaxed.

**The source repository is found from the project's configuration, not the
working directory.** `rdm review source` and the `--source` binding resolve it
the way a change review does (`docs/change-reviews.md` § "Source discovery"):
the cwd's checkout when it is the project's source, otherwise the project's
local `source.repo`. Run from another repository, or from no repository, they
read the configured one and report the same thing.

Source-bound needs-review writes stamp the resolved head/branch even when invoked
from another checkout. `review pending --format json` exposes `review_sha` and
`branch` for readback. Revalidation detects drift at workflow boundaries; git and
the plan Store do not share an atomic transaction.

**The default `base`, absent an explicit `--base`, is the item's recorded
`started_head`** — the commit the roadmap or task worktree was at when the
item's own work began, recorded by an explicit, write-once
`phase update`/`task update --start-commit <sha>`, independent of `--status`.
No status transition records this field as a side effect; a second
`--start-commit` against an item that already has a recorded value is refused
rather than silently skipped, and the original value is left untouched. In
practice, the `rdm-dispatch-phase` skill records it from its already-pinned
head immediately before an item's first implementer dispatch, skipping when a
value is already recorded. This scopes a phase's review, and the gate's
`--source`-bound `reviewed` write when it omits `--base`, to that phase's own
commits in a shared roadmap worktree — not every earlier phase's too. With no
`started_head` recorded (nothing has ever recorded one for this item), `base`
falls back to the merge-base with the project's default branch, exactly as
before, and `rdm review source`'s response carries a `baseNote` explaining the
fallback.

### Fail-closed probe semantics for (c)

The writer probes the item's worktree **once**, before its write, and hands
the gate that answer as data: a `rdm_core::worktree::WorktreeObservation`
(`none`, a `check`, or an `error` with the probe's message), which is also
`gate.check`'s `observed` input. The probe is the worktrees extension's
(`rdm_ext_worktrees::probe`); every writer — the operations and the CLI
alike, through `rdm_extkit::status::prepare_write` — takes the observation
through its `worktree.status` operation. Without the
worktrees extension there is no observation, so (c) is skipped as for the
server. Three distinct cases, and the distinction is
load-bearing:

- **No observation supplied** (the HTTP server, the `validate` backstop, a
  build or host without the worktrees extension, a unit test) — (c) is
  skipped. A request carries no project checkout to
  inspect.
- **Probe returns `Ok(None)`** — rdm manages no worktree for this item. This is
  the "if `rdm worktree` knows one" escape clause. (c) is skipped.
- **Probe returns `Err`, or returns output rdm cannot parse** —
  `Error::GateWorktreeUnobservable`. **An unobservable worktree is never a
  clean one.** Every probe error becomes this, including the probe's three
  caller-visible refusals (the worktrees extension's
  `Error::ReviewSourceItemMismatch` when a bound
  probe is asked about a different item, `Error::ReviewSourceBranchChanged`
  when a registered checkout moved off its branch,
  `Error::ReviewSourceDetached` when it is in detached-HEAD state — the
  refusal names the checkout, that it is detached, and the branch it was
  registered on); they are matchable apart
  from `Error::Git` — which now means only "the repository cannot be queried"
  — and their text lands in the refusal's `cause`. Because a probe `Err`
  observes nothing, it short-circuits (b)'s HEAD comparison and can never
  surface as a stale refusal.

Running `rdm phase update --status reviewed` from a cwd that is not a distinct
project repo degrades to no probe, and therefore skips (c). That is a
deliberate fail-open on (c) alone — (a) and (b) still apply — recorded here so
it reads as a decision rather than an accident.

A build without rdm-cli's optional `git` feature is the same case for the same
reason: it cannot resolve a worktree at all, so (c) is never applicable there.
The CLI reaches the probe and the gate only through the `phase.update` and
`task.update` operations, which `rdm phase update` and `rdm task update` call,
over the workspace `WorkspaceOwner` discovers (`rdm-cli/src/workspace.rs`,
where the `#[cfg(feature = "git")]` split lives: without `git` there is no
checkout to read), so the two builds cannot drift in *when* the gate enforces:
a build without the worktrees or gates extension simply offers no
`worktree.status` or `gate.check` for the operations to call. The CI
feature-matrix step (`cargo check -p rdm-cli --no-default-features …`) keeps
the feature split honest: the default-feature `cargo clippy`/`cargo nextest
run` gate cannot see a feature-only call reached from a feature-agnostic call
site.

### Worktrees are per-roadmap

`rdm worktree` keys a worktree to a **roadmap**, shared by all of its phases
(obsolete per-phase checkouts are never preferred or used as a fallback). A sibling phase's
uncommitted edit therefore blocks this phase's `reviewed` transition. That
matches `docs/verify-gate.md` § 8 ("pre-existing dirt the dispatch did not
create will now force rework"); the refusal names the dirty paths so an
operator can tell instantly that the dirt was not theirs.

## Opt-in: `gates.reviewed`

The gate is **off by default** and enabled per plan repo, or per project:

```bash
rdm config set gates.reviewed true                  # repo-only; --global is refused
rdm config set gates.reviewed true --project <p>    # this project only
```

Resolution, for the project being written to: `RDM_REVIEWED_GATE` env →
`RDM_GATES_REVIEWED` env → `[projects.<p>] gates.reviewed` in `rdm.toml` → the
plan-repo-wide `gates.reviewed` → `false`. Both env vars are loud overrides,
not fuzzy booleans: `"1"`, `"yes"`, `"True"` and `""` all error rather than
silently resolving to `false` and quietly disabling the gate.
`RDM_REVIEWED_GATE` wins when both are set.
`RDM_GATES_REVIEWED` (the generic `RDM_<KEY>` form `rdm config get` reports)
is enforced by the gate itself since per-project resolution landed; before
that only `RDM_REVIEWED_GATE` was.

**That rule lives in core, once.** `rdm_core::config::resolve_scoped_value`
is the whole precedence for every project-scopable key;
`rdm_core::config::resolve_reviewed_gate(project, repo, env)` is its boolean
projection for `gates.reviewed`, and
`rdm_core::config::reviewed_gate_enabled_at(plan_root, project)` is the
plan-root convenience over it for callers that hold no loaded `Config`.
`phase.update`/`task.update` (and so `rdm phase update`/`rdm task update`)
call `resolve_reviewed_gate` through `rdm_extkit`'s status-write
environment, and `rdm-server`'s phase and task routes run those same
operations, so the server resolves nothing itself. This is
CLAUDE.md's layering contract applied to a config key: two interfaces
re-deriving "is the gate on?" would drift — and the first draft of this phase
proved it, because the server-side copy silently lacked the
`RDM_REVIEWED_GATE` override the CLI had. Any future change to the precedence
now happens in exactly one place.

A missing or malformed `rdm.toml` resolves to `false` rather than erroring: an
unreadable config must never be the thing that *enables* a gate. (The
`gates` extension resolves it the same way, from the same function, when
`gate.check` or the `validate` backstop runs.) An invalid
`RDM_REVIEWED_GATE` or `RDM_GATES_REVIEWED` still errors, on every surface —
and because the gate is resolved on every update, not only on a `reviewed`
write, it fails **every** phase/task update on the CLI (`phase update`,
`task update`) and on rdm-server (`PATCH`), whatever status is requested.

Defaulting off is not timidity. It is what lets the gate ship without changing
behavior for a single existing plan repo, and what keeps rdm's own hermetic
harnesses green with comment-only edits: their seeded repos set no
`gates.reviewed` key, so the gate is `NotApplicable` there. (The two
`verify-workflow-do-auto*` harnesses that used to be named here were deleted by
`agent-orchestrated-dispatch` phase 6 along with the `--auto` → engine wiring
they asserted; `rdm-cli/tests/cli_phase.rs::reviewed_and_blocked_reason_read_back_as_json`,
which replaced `verify-skill-autopilot.sh`'s advance/park section, still seeds its own
keyless repo.)

**Enabled for rdm's own plan data (dogfooding, `agent-orchestrated-dispatch`
phase 6).** `gates.reviewed = true` is set in rdm's plan repo, so every
`--status reviewed` write on rdm's own phases and tasks — including the prose
orchestrator's terminal write — goes through the three preconditions for real.
Two consequences worth stating plainly:

- The hermetic harnesses are unaffected. Each seeds its own plan repo with no
  `gates.reviewed` key, and resolution is per plan root and project, so they keep seeing
  `NotApplicable`. Nothing about turning it on here leaks into a fixture.
- The orchestrator surfaces a refusal **verbatim** and parks the item
  `blocked` with that text in its reason. No orchestrator invokes the override,
  on any refusal. A refusal is information — each message already names the
  missing record and the command that would create it — not an obstacle to
  route around. An approval that triage commits made stale is not waived: the
  dispatch records a follow-up review of just those commits (see
  [change reviews](change-reviews.md) § "Follow-up reviews"), and the gate
  accepts it through its chain.

## Fail closed: the implied `gates` requirement

A gate that is enabled but enforced by nothing would let every `reviewed`
write through. So **`gates.reviewed` resolving `true` anywhere in a plan repo
implies the requirement `gates = "*"`**, merged into the repo's
`[extensions.required]` table (`rdm_core::config::implied_requirements`,
merged by `rdm_core::root::required_extensions`):

- "Anywhere" is the repo-wide key or any `[projects.<p>]` table, under the
  env overrides. `RDM_REVIEWED_GATE=true` over a config `false` requires the
  extension; `RDM_REVIEWED_GATE=false` over a config `true` does not.
- An **invalid** `RDM_REVIEWED_GATE`/`RDM_GATES_REVIEWED` value still implies
  the requirement: an unreadable override must not drop it.
- An `rdm.toml` that does not parse implies nothing, consistent with "an
  unreadable config is never what enables a gate".
- An explicitly declared `gates` range wins over the implied `*`.

The existing requirement check then does the rest (`docs/extension-host.md`
§ "Required extensions"): a build without the `gates` extension (built without
`ext-gates`, with nothing trusted under the name) refuses **every** command on
the repo but `rdm ext`, help, version and bare `rdm cost`. The refusal names
`gates *` and adds `— required because `gates.reviewed` is enabled for this
repo` when the repo does not declare it. `rdm ext list` and `rdm ext doctor`
list the implied requirement.

Inside an operation the same rule fails closed again: when no extension offers
`gate.check`, `phase.update`/`task.update` refuse a `reviewed` write while the
gate is enabled, and refuse a `gate.override` as having nothing to bypass.

The escape hatch for a build that lacks the extension is
`RDM_REVIEWED_GATE=false`: env wins, so the requirement is then not implied.

One cost follows: in a repo with the gate enabled (rdm's own plan repo among
them), every command builds the extension host for the requirement check,
where a repo requiring nothing builds none.

## The validate backstop

The `gates` extension subscribes to `validate` on `phase` and `task`
documents, with full detail. For every change in a host-run changeset that
**modifies** an existing phase or task from a status other than `reviewed` to
`reviewed`:

- **Gate disabled.** A `gate.override` in the call context is refused
  (`GateOverrideGateDisabled`'s text); otherwise the write is accepted.
- **Gate enabled, override in the context.** The override must be a string
  with a non-empty reason and an actor, and the new document's
  `gate_override` must record that reason and actor; otherwise the changeset
  is refused (`the reviewed gate's override for <item> is not recorded in
  gate_override`).
- **Gate enabled, no override.** Preconditions (a) and (b) must hold, with no
  worktree observation — the server's documented surface.

A subscriber sees only the operation, the context and the documents, so it
cannot rebuild the writer's probe: the HEAD match and (c) are `gate.check`'s
alone. The backstop is **never stricter than `gate.check`** on a write
`gate.check` approved: an override decision is recorded by that same write; a
satisfied decision found an approving review at the observed HEAD, and with no
observation every approving candidate counts as at HEAD while the search
continues past broken follow-ups; and a status update writes no plan or
review. Created and deleted documents (create, archive, split, relocate) are
not transitions, so they are never gated, as they never were.

The backstop sees only writes made through the extension host — `rdm op
call`, generated commands (`rdm phase update`/`rdm task update` among them),
nested calls, and every rdm-server route, which writes through those same
operations.

## The operator override

```bash
rdm phase update <stem> --status reviewed --override-gate "<reason>" --roadmap <r>
```

- It waives **(a) and (b) only**. Precondition (c) still applies — a dirty
  worktree means the reviewed code is not the committed code, which no operator
  intent can make untrue. The `GateWorktreeDirty` message says so explicitly,
  or an operator reads the refusal as a bug in the override.
- An empty or whitespace-only reason is refused: an audit trail that explains
  nothing is worse than none.
- It requires `--status reviewed`. Passing it with any other status is
  **rejected**, not silently ignored — otherwise an operator records a bypass
  on an item that was never gated. Through `phase.update`/`task.update` the
  override is the `gate.override` call-context entry, checked first: a
  non-string value, a status other than `reviewed`, or a context with no actor
  is refused before anything else about the write.
- It requires the gate to be **enforcing**. Passing it while `gates.reviewed`
  resolves to `false` (the shipped default) is likewise **rejected**
  (`GateOverrideGateDisabled`), for the same reason: there is nothing to
  bypass, so honoring the request would silently discard the reason and actor
  the operator supplied and leave `rdm phase show` disagreeing with what they
  asked for. The refusal names both remedies — drop the flag, or
  `rdm config set gates.reviewed true`. This is the one thing a *disabled* gate
  still does; a write with no override is unaffected. The alternative — stamping
  a `gate_override` block on an item that was never gated — was rejected because
  the record would then mean "a bypass happened" on a write that bypassed
  nothing.
- The reason, the actor (on the CLI resolved exactly as a review's author is:
  `RDM_REVIEW_AUTHOR` → `$USER`/`$USERNAME`; through an operation, the call
  context's actor) and the date are recorded in a
  `gate_override` frontmatter block, surfaced by `rdm phase show` /
  `rdm task show` in both text and JSON.
- It is **cleared whenever the item leaves `reviewed`**, including through the
  ungated primitives, so a stale override can never authorize a later
  `reviewed` write. A *satisfied* gate also clears it: once real records exist,
  the bypass is no longer what authorizes the status and must stop claiming
  otherwise.

**The override is an operator's tool only.** No orchestrator invokes it: not
the `rdm-dispatch-phase` orchestrator, not the autopilot lane. The dispatch
skill once carried a waiver that let its orchestrator pass `--override-gate`
on a `GateStaleChangeReview` refusal when triage had changed no executable
behavior. That waiver is gone. A stale approval is now cleared by a follow-up
review of the commits since the approved head, which is cheap because the
delta is small, so the case the waiver existed for has a review instead of a
bypass. That no orchestrator overrides is held by convention and code review
rather than an automated check:

- *(Historical, retired by the operator amendment to
  `task/retire-static-grep-harnesses`, 2026-09-23.)* `scripts/verify-skill-autopilot.sh`
  § 5 used to grep the autopilot surfaces (the local skill plus both shipped
  templates) for the flag, behind a planted-mutation self-test.
- *(Historical, retired with the dispatch engine in `agent-orchestrated-dispatch`
  phase 7.)* `scripts/verify-workflow-dispatch.sh` § 11 also greped the
  **orchestrator** surfaces by *discovery* — walking every agent-facing
  instruction surface in the repo and refusing if any mentioned the flag. That
  was a static grep over prose and templates, the class
  `task/retire-static-grep-harnesses` owns.

The enforcement that survives is core's own refusal to honour an override
that lacks a reason, plus `rdm-ext-gates/tests/gate.rs`'s
`an_override_waives_a_and_b_but_never_c` /
`an_empty_override_reason_is_refused` /
`an_override_is_recorded_then_cleared_on_leaving_reviewed`.

The discovery shape is the point. A later phase that introduces a new
orchestrator — whatever it is named, and whether it is a workflow script, a
skill, or a shipped template — is covered the moment its files land, with no
edit to the harness and no third copy of the check to write. § 11d proves that
property directly: it plants a deliberately non-existent
`.claude/skills/rdm-orchestrate/SKILL.md` and
`.claude/workflows/rdm-wf-orchestrate.js` in a scratch tree and asserts both are
caught. § 11a holds the floor from the other side, failing if discovery ever
finds implausibly few surfaces or misses any of the four dispatch ones.

Docs and Rust sources are deliberately out of scope — this file documents the
flag and `rdm-cli` implements it. What may never mention it is anything an
autonomous agent reads as instructions.

## Design record: gated sibling entries, not a required parameter

A measurement of the tree — `grep -rn` over the three primitives *and* their
gated siblings, which together are the whole population a required `gate`
parameter would have touched — finds **176 matches = 8 definitions + 168 call
sites across 21 files**, of which only **11 are production** and **157 are
test**. (The 8 "definitions" include `rdm-server`'s own `update_phase` /
`update_task` handler functions, which share the names.) Adding a trailing
`gate` parameter to the three public primitives would therefore have required
168 mechanical edits, 157 of them in test code, producing an unreviewable diff
and a one-shot `clippy -D warnings` / `nextest` cliff across five crates.

**Rejected.** Instead the three public signatures stay byte-identical and gain
siblings that stamp the gate's decision:

- `ops::phase::update_phase_with_gate_override` (now `rdm_ext_roadmaps::ops::phase`)
- `ops::phase::update_phase_with_estimate_and_gate_override` (now `rdm_ext_roadmaps::ops::phase`)
- `ops::task::update_task_with_gate_override` (now `rdm_ext_tasks::ops`)

Each takes the same argument list plus a trailing
`gate_override: GateOverrideUpdate`: the decision `rdm_ext_gates::decide` (or
`gate.check`) made for the write. (They were the `*_gated` entries, taking a
`&ReviewedGate`, until the gate moved out of core into the `gates`
extension.) Blast radius when introduced: **4 production call-site moves, 0
test edits**.

`update_phase_with_estimate` does **not** delegate to `update_phase` (both call
`apply_phase_update` independently), so each needs its own sibling.

### Exactly one store write per call

Each `*_with_gate_override` entry is a thin shell over a shared private
`*_inner(…, gate_override: GateOverrideUpdate)`. A wrapper that called the ungated
primitive and then wrote `gate_override` separately would journal the path
twice and trip `rdm-store-fs`'s content-digest optimistic-concurrency
precondition ([why there is one](decisions/refuse-stale-writes-by-content.md)). Single write is a hard
requirement, not a style preference.

The gate is decided **before** the load+write — `gate.check` is read-only and
the writer stamps its decision — so a refusal leaves the file untouched.

### The ungated allowlist

Five production call sites stay on the unchecked primitives, deliberately.
None can ever write `reviewed`:

| Site | Status written | Why |
|---|---|---|
| `rdm-ext-roadmaps`' `phase.stamp-review` | `NeedsReview` | the phase half of `rdm review restamp`, reached through the host; gating it would be inert and would put the `cli_loops::worktree_review` test at risk |
| `rdm-ext-tasks/src/ops.rs` ×3 (was `rdm-core/src/ops/task.rs`) | `Done` / `WontFix` / `None` | `consolidate_task_into_roadmap` and `merge_tasks`, internal to the tasks extension |
| `rdm-ext-tasks`' `task.stamp-review` | `NeedsReview` | the task half of `rdm review restamp`, reached through the host |

This boundary was previously held by `scripts/verify-reviewed-gate.sh`, a
static call-graph grep over `*.rs` source with planted-mutation self-tests. It
was retired by the operator amendment to the `retire-static-grep-harnesses`
plan (2026-09-23), which extended the grep-only-harness retirement to
Rust-source greps as well as prose. The convention — every non-test call to an
ungated primitive stays on the allowlist above, and every user-facing
status-write surface decides the gate and writes through a
`*_with_gate_override` entry — is now held
by convention, the "Deliberately UNGATED" comments at each allowlisted call
site, and code review, rather than by an automated check.

**Follow-up (deferred):** rename the ungated primitives to `*_unchecked` once
the 142 test call sites can be swept as a standalone mechanical commit rather
than inside a behavioral phase. The allowlist holds the boundary until then.

## Non-goals

- **`--status done` is not gated.** `done` is written after a land — by
  `rdm-land` or an operator's explicit `--status done --commit <sha>` — by
  which time the item's `reviewed` transition has already been gated.
- **The primitives themselves are not gated.** They are deliberately
  unchecked; the allowlist harness, not a runtime check, is what bounds their
  callers. `rdm-ext-gates/tests/gate.rs`'s
  `gated_entry_refuses_where_ungated_primitive_writes` asserts the split is
  intentional and visible rather than an oversight.
- **The gate checks records and nothing else.** `rdm-land` marks a landed
  item `done` directly, with a recorded commit, after the fast-forward.

## Coverage

The gate is enforced on every surface, and each is covered where it can
actually fail rather than only where its call site can be grepped:

| Surface | Coverage |
|---|---|
| the rule itself | `rdm-ext-gates/tests/gate.rs` — every branch, the fixed order, and the fail-closed probe cases against `MemoryStore` + observations built as data (a local `MemoryWorktreeProbe` double); the override read from a call context (`an_override_reaches_the_gate_through_the_call_context`, `an_override_without_an_actor_is_refused`, `a_non_string_override_is_refused`). The refusal codes and texts in `rdm-ext-gates/src/error.rs` |
| follow-up chains | `rdm-ext-gates/tests/gate.rs` — one negative per chain invariant (`a_review_that_follows_itself_terminates_and_is_refused` and `a_hand_written_cycle_terminates_and_is_refused` for 1; `a_follow_up_whose_followed_review_is_missing_is_refused` and `a_follows_id_that_can_name_no_review_file_is_a_missing_link` for 2; `a_chain_cannot_borrow_another_plans_full_review` and `a_followed_review_that_is_not_a_change_review_is_refused` for 3; `a_followed_review_that_did_not_approve_breaks_the_chain` for 4; `a_followed_review_left_submitted_breaks_the_chain_and_names_the_fix` and `a_followed_review_that_was_dismissed_or_never_submitted_breaks_the_chain` for 5; `a_follow_up_that_does_not_start_where_the_followed_review_ended_is_refused` for 6; `a_gating_comment_the_tip_did_not_recheck_breaks_the_chain` and `a_gating_comment_only_an_earlier_follow_up_rechecked_breaks_the_chain` for 7), the two- and three-link accepted chains, with and without rework, the middle-link and through-a-valid-middle cases, the fail-closed link read, the search rules (`a_full_approve_at_head_satisfies_the_gate_beside_a_broken_follow_up`, `a_chain_failure_at_head_is_reported_in_preference_to_a_stale_review`, `the_first_chain_failure_by_review_id_is_the_one_reported`), the no-probe cases, the override, and a task item |
| stale selection | `rdm-ext-gates/tests/gate.rs` — `a_stale_refusal_names_the_follow_up_whatever_order_the_ids_sort_in` (both id orders), `a_stale_refusal_names_the_tip_of_a_three_link_chain`, `unrelated_stale_reviews_tie_break_by_review_id`, `stale_reviews_that_all_follow_each_other_still_name_one_deterministically` |
| starting a follow-up | `rdm-core/src/change.rs` tests (`resolve_follow_up_target_*`: ancestry, the reverse direction, no merge base, the empty range) and `rdm-core/tests/ops.rs` (`create_review_*follow*`: the stamped base, the inherited plan, each refusal) |
| the `validate` backstop and `gate.check` | `rdm-ext-gates/tests/validate.rs` — an in-process host with a stand-in writer: a write into `reviewed` refused without records and accepted with them, an override recorded or not, an override of a disabled gate, writes that do not enter `reviewed`, and each `gate.check` decision |
| `phase.update` / `task.update` | `rdm-ext-roadmaps/tests/gate_check.rs`, `rdm-ext-tasks/tests/gate_check.rs` — the update hands a stand-in `gate.check` its item and stamps its override, a refusal stages nothing, and without a `gates` extension an enabled gate refuses while a disabled one writes; the `op_parity` rows for both commands |
| the implied requirement | `rdm-core` `config::tests::implied_requirements_*` and `root::tests::required_extensions_merges_the_implied_gates_requirement`; `rdm-cli` `extensions::tests::a_gates_enabled_repo_is_refused_without_the_gates_extension` (and the injected-env case); `rdm-cli/tests/cli_ext.rs::a_gates_enabled_repo_requires_the_gates_extension` |
| `rdm-cli` | `rdm-cli/tests/cli_gate.rs` — the full ladder end to end through the real binary, against a temp plan repo and a real `rdm worktree add` worktree; the follow-up chain accepted and refused for a phase and a task, the three-link chain, and the stale refusal naming the follow-up. `rdm-cli/tests/cli_review_change.rs` — `review start --follows` and each of its refusals |
| the web UI | `rdm-cli/tests/web/reviewed_gate.rs` — `PATCH` to `status: reviewed` refused **409** per precondition (the gates extension's errors, mapped by class: `problem::tests::from_extension_error_maps_each_class`) and allowed once the records exist, for phases and tasks; plus the opt-in and other-transitions-unaffected cases, and a follow-up over a `request-changes` full review refused **409** naming the link, and accepted once it records the gating comment as checked again |
| the worktree probe (`rdm_ext_worktrees::probe::RepoWorktreeProbe` over `rdm-git`'s `GitWorktreeRepo`) | `rdm-ext-worktrees/tests/git_probe.rs`, against real git — the roadmap-over-stale-phase resolution (`probe_prefers_shared_roadmap_over_stale_phase`, `probe_falls_back_to_the_roadmap_worktree_for_a_phase`), the task branch (`probe_resolves_a_task_worktree`), dirty-path reporting (`probe_reports_a_dirty_worktree_with_its_paths`), benign misses (`probe_reports_no_worktree_rather_than_failing_on_a_miss`); `rdm-ext-worktrees/tests/host_probe.rs` over the host's workspace ports; `status_porcelain_at` erroring outside a repo stays in `rdm-git`'s tests |

The threading (the ungated allowlist and the gated-entry boundary) was
previously covered by `scripts/verify-reviewed-gate.sh` §§ A–C; that harness
was retired (see "The ungated allowlist" above) and it is now held by code
review rather than an automated check. The feature split (the worktree side
taken in one place, `rdm_extkit::status::prepare_write`, through the
`worktree.status` operation, and the gate reached only through the
`gate.check` operation) lost only its static single-call-site
grep (§ D) — CI's feature-matrix step (`.github/workflows/ci.yml`'s
`cargo check -p rdm-cli --no-default-features` and its sibling checks) still
fails the build if an update arm calls a feature-only crate without the
feature guard.

The web UI row exists because a static call-site grep cannot see a gate
that is wired but not enforcing: a wrong config key, a wrong file, or an error
variant falling through to the wrong HTTP status would all leave the grep
green. It asserts the refusal an HTTP caller actually receives.

## See also

- [`docs/verify-gate.md`](verify-gate.md) — the `dispatch.verify` command and
  the `rdm verify run` / `rdm verify resolve` CLI surface over it.
- [`docs/plan-review-gate-policy.md`](plan-review-gate-policy.md) — the
  recorded `planned`-status decision.
- [Refuse stale writes by content](decisions/refuse-stale-writes-by-content.md) — the
  content-digest precondition the single-write requirement above protects.
