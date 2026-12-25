# Autonomous roadmap loop (`rdm-autopilot`)

`rdm-autopilot` is the capstone of rdm's autonomous-execution skills: it drives
**one named roadmap** from `not-started` to `reviewed` with no per-phase human
approval. It is the *active driver* — it composes the per-phase skills built in
the earlier phases rather than re-implementing them:

- [`rdm next`](#the-loop-driver) — the deterministic selector that picks the
  next actionable phase and doubles as the termination oracle.
- `rdm-estimate` — rates a phase's difficulty and derives its model tier.
- `rdm-dispatch-phase` — runs one phase end-to-end (plan → independent plan
  gate → implement → `rdm-review`) and returns a structured outcome.

`rdm-estimate` and `rdm-dispatch-phase` are invoked **behind an `Agent`
subagent boundary**, not inline: each phase is dispatched as its own subagent
that runs estimation (if needed) and dispatch internally and returns only the
structured outcome. The loop never runs those skills directly with the `Skill`
tool — see [Context isolation](#context-isolation) for why.

The skill is emitted by `rdm agent-config claude --skills`, alongside the other
generated skills:

```bash
rdm agent-config claude --skills --project <proj> --out .
```

pi gets the skill too, from `rdm agent-config pi --skills`.
[pi support](./pi-support.md#working-through-a-roadmap) says how to use it there
and where it differs from what this document describes.

It is invoked with a **required roadmap slug** (from `$ARGUMENTS`), optionally
followed by flags. The loop never roams to another roadmap — choosing *which*
roadmap to advance stays a human decision.

## History: the retired workflow twin

`.claude/workflows/autopilot.js` existed as a parallel Workflow-tool
implementation of this same loop; phase 3 of `prose-autopilot-orchestration`
retired it in favor of this prose skill — see
[`docs/workflow-vs-prose-boundary.md`](./workflow-vs-prose-boundary.md) for why.
The mechanics that twin made explicit still hold for this prose driver:

- **It drives off *persisted* status.** The per-phase unit persists no *terminal*
  phase status — it does stamp the phase (or task) `in-progress`, best-effort,
  before it starts working the item (a `--plan-only`
  run skips that stamp, since it never implements) — and `rdm next` returns
  only `not-started`/`in-progress` phases, so the loop writes the terminal
  status itself: `reviewed` → `rdm phase update --status reviewed` (advance),
  `escalated` → `--status blocked --reason "[code|plan|replan] …"` (park). `rdm next` reading that status back is what steps the loop forward
  and is the **normal-mode termination oracle** (it eventually returns
  `nothing`). There is no in-memory `seen` Set in normal mode.
- **`--plan-only` uses a re-return guard.** Because a plan-only dispatch never
  advances status, `rdm next` keeps returning the same phase; a `planOnlySeen`
  Set stops the run when a vetted phase comes back, rather than re-vetting it
  forever.
- **Marking done stays with landing.** The loop's advance step writes only
  `--status reviewed`; it never marks an item done, lands, or touches `main` —
  `rdm-land` does that.

## The per-phase unit: the prose orchestrator

Since `agent-orchestrated-dispatch` phase 6 the per-phase unit is **not** a Workflow. It is
`.claude/skills/rdm-dispatch-phase/SKILL.md`, a prose procedure the driving session loads with
`Skill` and executes in its own turn. `rdm-do` (both modes) is a shim onto it, and
`rdm-autopilot` step 4 enters it the same way. The `rdm-wf-dispatch-phase` engine it replaced
was retired outright by phase 7 of the same roadmap — see
[`docs/workflow-vs-prose-boundary.md`](./workflow-vs-prose-boundary.md) § "Retirement record".

**Why `Skill`, never `Agent`.** An `Agent`-spawned subagent has no `Workflow` tool at all: it is
absent from both its loaded and its deferred tool lists, so the call cannot be formed, and the
same-named Skill route inside a subagent returns only a shim carrying an unsatisfiable
`Invoke: Workflow(...)` directive (`docs/workflow-schemas.md` § "Orchestrator /
Workflow-reachability spike"). The orchestrator makes two Workflow calls, so it can only run in a
session that already holds the tool.

**What is delegated, and what is not.** Only the **planner**, the **implementer**, the **plan
reviser** and the **rework implementer** are dispatched to `Agent` subagents — none makes a
Workflow call, and isolating their contexts (and running each on its own resolved profile) is the
whole remaining reason to delegate. Everything else stays in the loaded session: both Workflow
calls, verification, triage, every gate read and every status write. Collapsing any of those four
roles inline ("inline-collapse") destroys the independent check the lane is built on and runs the
role on the session's model instead of its resolved one; delegating a Workflow call or a status
write is simply impossible or unsafe.

**Project guidance.** Each of those four agents runs `rdm guidance show` for its own stage before it
starts: the planner and the plan reviser at `plan`, the implementer and the rework implementer at
`implement` for the paths they will touch. They read it at the base of the item's change, the text
its reviewers judge by. The command goes in the brief; its output never enters the orchestrator's
context. See [Guidance selection](specs/review/guidance-selection.md).

**Per-round routing.** The lane reads `rdm model resolve` for every role, at every round:

- The lane resolves `plan` and `implement` at the worktree/identity step, from the item's `model`
  tier (`--tier <T>`, none when the item carries no tier or is a task), and **records the step-4
  `plan` and `implement` resolutions on the run as round 0** (`rdm run round … --round 0`). The
  review roles (`review-find`, `review-verify`, `review-consolidate`, and `review-find-cross` when
  set) are recorded as round 0 too. Each round's `provider` comes from `model resolve`'s
  `provider` field.
- **The lane resolves `plan-revise` before each plan-revise round and `implement-rework` before
  each code-rework round**, passing `--prior-escalations` (the previous round's `escalations`) and
  that round's signals (`--blocking-finding`, `--verify-failed`), and records each as the next
  round. A retry round after a blocking finding or a failed verify gate therefore runs on a
  stronger profile.
- **Each plan-revise round runs `rdm-revise` in a dispatched plan-reviser `Agent`** on the resolved
  `plan-revise` profile, not in the main session.
- `review-verify` is resolved with `--item-tier`, so the refuter is at least the implementer's tier
  for the item. `review-find-cross`, when set, is passed to the code-review engine as
  `crossFindModel`/`crossFindEffort`; the plan-review driver does not forward it.
- **The dispatch rule.** An `Agent`-dispatched role goes out through the `agent` definition
  `rdm model resolve` reports. A generated `rdm-m-*` definition (a non-alias or gateway model id)
  is passed as `subagent_type` with no per-call model. An alias model goes out as the static effort
  definition (the `rdm:`-scoped name in plugin installs) plus the per-call alias. A missing
  generated definition escalates instead of falling back to an alias. See
  [`docs/model-profiles.md`](model-profiles.md) § "Agent definitions for non-alias models".

**The sequence.**

```
Skill(rdm-dispatch-phase)
  1  resume check: the item's review set (see below), never the global queue
  2  worktree add (idempotent) → review source --on <item>   ← identity pinned ONCE
  3  resolve + record round 0 for every role (plan/implement from the item's tier)
  4  phase/task update --status in-progress                  (skipped under --plan-only)
  5  Agent: planner → plan create --implements [--supersedes] + '## Verification command'
  6  Workflow: rdm-wf-plan-review  persist → plan/<slug>      (local copy only; see below)
  7  poll plan show --format json → approved | changes-requested | draft | superseded;
     changes-requested → resolve plan-revise → Agent: plan-reviser runs rdm-revise → 6 again
  8  Agent: implementer in the pinned worktree → commit      (brief carries the approving plan
                                                              review's open comments)
  9  verify run (exit 2 → the plan-recorded command, run in the pinned checkout);
     a failure → rework implementer → 9 again; the same failing checks twice → park
 10  Workflow: rdm-wf-review-refute-fix persist → change/<head>, gate:false
 11  triage every comment: addressed(--applied-commit) | wont-fix, each with a reply
     (resolve implement-rework per code-rework round; Agent: rework implementer)
     a finding against the plan itself → 5 with --supersedes, 6, 7, 8, then on to 12
 12  verify the new head, then re-review by rule: the engine, given the prior review and the
     item's gating comments, returns none | follow-up | full
 13  resolve the approving plan review's open comments and close it (plan repo only), then
     phase/task update --status reviewed, source-bound, through the core gate
 14  return OUTCOME + planId + reviewIds
```

**Verification.** Step 9 runs [`rdm verify run`](specs/review/verify-gate.md) in the item's worktree.

- **No command is set (exit 2).** The orchestrator runs the one line under `## Verification command` of
  the approved plan. The planner took it from the project's CI configuration, else from
  `docs/principles.md`, else from `CLAUDE.md` or `AGENTS.md`. It is
  [never written to the configuration](decisions/guessed-verify-commands-are-not-configured.md). If the
  plan has none either, the item is parked with `[code] no verification command resolved from
  dispatch.verify or plan/<slug>`.
- **There is no worktree to run it in (exit 3).** That escalates too: the command is known, and running
  it elsewhere would prove nothing.
- **The command fails.** That starts a round of rework, and the new commit is verified before any review.
  The [escalation protocol](escalation-protocol.md#code-rework-is-bounded-by-progress-and-by-consequence)
  says what bounds the rounds. An item they do not help is parked with `[code] verification fails as
  before: <checks>`.

The rework implementer is given the command and the last 4,000 characters of its output.

**The persisted trail is the archeology.** A Workflow journal lives outside the plan repo and
disappears. What survives is `plan/<slug>`, the review that approved it, the `change/<sha>`
review, and one `addressed`/`wont-fix` resolution with a reasoned reply per comment — written
with the same commands a human uses, which is what makes a human's review and an engine's review
interchangeable.

**The item's review set** is what both the resume check and the triage work list read, and it is
scoped to the item by construction: `plan list --implements <item>` gives the item's plans, `review
list --on <item> --state submitted --verdict request-changes` gives reviews of the item document,
and `plan show <plan-slug> --format json` gives each plan's own `reviews[]` plus the
`change_reviews[]` recorded against it. `rdm review requests` is deliberately *not* used for this:
it is shorthand for `review list --state submitted --verdict request-changes` with no target filter
and no `--on` flag, so it returns every pending review in the project. Triaging off that queue would
dispatch a fix for another roadmap's comment into *this* item's pinned worktree and record an
`--applied-commit` from the wrong branch, and two concurrent dispatch runs would race each other for
the same entries. The completion check is scoped the same way, so another item's open review can
never block this item's terminal write. An "open review" in this set is a submitted
`request-changes` review. An approving plan review that is still `submitted` with open comments is
the normal state between plan approval and the terminal write, and never sends a resumed run to
triage.

**What a plan review decides.** A second agent checks every claim against the documents and the tree.
A `confirmed` one, whether two passages that cannot both hold, a step that relies on something that does
not exist, a broken written rule or a structural problem, sends the plan back through the revise loop,
up to `--max-plan-revise`. Each revised plan is reviewed again, and every pass is given the reviews
already on the plan. Three things park the item for a person instead: a contradiction of the recorded
Intent, an architecture rule broken in two rounds or disputed by the planner, and a claim nobody could
check. Everything else is an observation and holds nothing back.

**An approving plan review's comments go to the implementer.** The comments an approving review leaves open are not triaged before
implementation. The dispatch reads them with `review list --on plan/<plan-slug> --state submitted
--verdict approve --open-comments` and puts them in the implementer's brief, and the implementer
reports what it did about each. Just before the `reviewed` write the dispatch runs the same read
again and resolves every comment still open: `addressed` with the source commit that dealt with it,
or `wont-fix` with the reason. It then closes the review as `addressed`. That step writes only to
the plan repo, so the head the code review approved does not move. Only the item's current
`approved` plan is read; reviews of a plan it superseded are left as they are.

**Triage routing** is decided by the comment's own anchor and stored target, not by who wrote
it. A comment carrying a `path`, a `range`/`file` `target`, or an `intended_path` is a SOURCE
comment — so a finding whose anchor fell back to whole-document still reaches an implementer:
an implementer subagent fixes it in the pinned worktree and its commit SHA becomes the
`--applied-commit`, with a pinned `rdm:src/<path>@<sha>[#L<n>]` permalink in the reply. A comment
whose `target.level` is `plan-item` is a PLAN-DOCUMENT comment. On a `change/` review it is a code
reviewer's finding about the item document or its plan (the comment stores which, as `document`):
the orchestrator edits that document's body in the plan repo through the CLI, commits the edit on
its own, and resolves the comment `addressed` with that plan-repo SHA; the source head does not
move. On a review whose own target is a plan-repo document it goes
through `rdm-revise`, which edits the document body in the plan repo — the reason SOURCE comments
may not go there: that skill never edits source files. A failed acceptance criterion with no
file is handled like a whole-change source comment, and a criterion that no command can show is
closed `wont-fix` with the proposed rewrite as the reply: a person changes the criterion. Every route records the commit that made
the fix: `--applied-commit` accepts a source-repo or a plan-repo SHA and stores which repository
it resolved in. What a code finding's comment asks for follows from its `disposition`. A `confirmed`
one is fixed. An `out-of-scope` one is closed `wont-fix` as future work. An `advisory` one or an
`observation` is fixed when the fix is small, else filed or closed with a reason, and gets at most one
pass of its own per run. A `could-not-run` one beside a finding that gates goes to the implementer as
unverified. A review whose only open question is a `could-not-run` claim escalates, and a person
decides. A finding that repeats a comment already
settled on the item is persisted with a `Repeats:` line naming that comment; it does not gate, and
triage closes it `wont-fix` by reference to that comment once it has confirmed the match.
A comment marked `disposition: correction` is a narrower claim a refuter verified while rejecting a
finding: it never gates, and triage fixes it when the fix is small, files it, or closes it `wont-fix`
with a reason. A finding that did not survive is on the review too, as a comment already closed when
the review was written, and triage skips it.

**Triage of a late review.** A code review that two or more fix rounds came before is late, and its summary
has a line that begins `Late review:`. A small finding that it confirmed has `disposition: let-through` and
holds nothing back: triage files a task for it and closes the comment `wont-fix`, with a reply that names
the task. Triage also makes no source commit for an `advisory` finding, an `observation` or a `correction`
of such a review, because every commit needs another review.

**Three routes out of a review that holds the work back.**

- **Fix.** A confirmed finding goes to the rework implementer, and the next review checks it again. Each
  further round needs a finding that no earlier review recorded, or one that now fails in another way, and
  after two fix rounds a serious one. [`docs/escalation-protocol.md`](escalation-protocol.md) § "Bounds"
  has the rule.
- **Re-plan.** A refuter marks a finding with a `Plan change:` line when no implementation of the approved
  plan could avoid it. The planner then writes a plan that supersedes the current one, a plan review
  approves it, and the implementer works from it on the same branch. The item's start commit does not
  change.
- **Escalate.** A finding that fails as before after a fix goes to a person, as does a claim nobody could
  check, a serious finding that is still confirmed after four fix rounds, and a new plan that would
  contradict the Intent or change an acceptance criterion.

**Reproductions run in a throwaway worktree.** A claimed defect counts only when a refuter
reproduced it. The dispatch always opts in to that, because it reviews its own implementer's commits:
it picks a `worktreeId` for each engine call, passes the project's review rules beside it, and removes
the worktree as soon as the engine returns. The condition for opting in, and what remains at risk, are
in [`docs/workflow-schemas.md`](workflow-schemas.md) § "Who may let a review run the change's code".

**Re-review by rule.** After triage the orchestrator does not choose what to review again. It
calls the code-review engine once more with the item's latest change review as `prior`: its id,
verdict, head and plan, the item's gating comments as `rdm review gating --on <item>` prints them, and as
`reviews` the change reviews of all the item's plans, as `rdm plan show --format json` prints them. The
engine counts the fix rounds from `reviews`, so a resumed run counts the same.
Like every code-review call, this one also carries the item's settled findings
(`rdm review settled`), read again after triage, so a finding just resolved `wont-fix` does not come
back as a blocker. The engine returns one of three `reReview` results:

- `none`: the prior review approved and HEAD has not moved. Triage committed nothing to source
  (replies, `wont-fix` resolutions, or plan-repo fixes), so the approval stands and no agent runs.
- `follow-up`: triage committed source fixes, and the prior review approved or its gating comments say
  what held the work back. One dedicated reviewer looks at only the commits since the reviewed head and
  at the comments they were meant to address.
  The review is persisted as following the prior one, and the gate accepts it through that chain.
- `full`: the whole change is reviewed again. That is so after a new plan, after an escalated review, when
  HEAD did not move after a request for changes, and when the prior review has no gating comments the
  engine can use (a person's review, for one).

A `follow-up` and a `full` review both check every earlier gating finding again, with the refuters that
check new ones. Fixed ones are recorded as closed comments, and the follow-up records which comments it
checked, which is what lets the gate accept a chain through a review that requested changes.

A follow-up that leaves comments is triaged like any other review and becomes the next `prior`.
See [`docs/workflow-schemas.md`](workflow-schemas.md) § "Source-bound standalone code review" for
the engine side and [Follow-ups](specs/review/follow-ups.md) for the record.

**Refusal as escalation.** The terminal write is source-bound
(`--source`/`--base`/`--expected-head`/`--expected-branch`) and goes through the core
`gates.reviewed` gate, which is enabled for rdm's own plan repo. A refusal is captured verbatim,
parked as `blocked` with that text in the reason, and returned as `outcome: 'escalated'`. The
orchestrator never passes `--override-gate`: a refusal is escalated, never bypassed, and an
approval made stale by triage commits is cleared by the follow-up review above.

**No downstream divergence.** The distributed `skill-dispatch-phase-cli.md` makes the same
`rdm-wf-plan-review` call as the local copy (since `task/sync-dogfood-and-shipped-skills`).

**How it was accepted.** By dogfooding, and improved iteratively from what a real drive surfaces
(operator, 2026-09-20). There is no smoke-run gate and no harness greps the prose; the real-binary
gates around it (`cargo nextest run`, which includes the Rust `distribution` tests over the
emitted templates and the checked-in plugin tree, and the Rust review workflow tests) are what protect the lane.

## End-to-end flow

```
pick roadmap (human)
      │
      ▼
┌─────────────────────────────────────────────────────────────┐
│  rdm next --roadmap <slug> --format json                     │
│      result = phase ────────────────┐                        │
│      result = nothing ──────────────┼──► stop → summary      │
│      result = blocked-on-deps ──────┘                        │
│                                                              │
│  ┌── Agent subagent (isolated context) ──────────────────┐  │
│  │  difficulty unset? ──► rdm-estimate <slug> <phase>     │  │
│  │  rdm-dispatch-phase <slug> <phase>                     │  │
│  └── returns {roadmap, phase, outcome, summary, findings} ┘  │
│                                                              │
│      outcome = reviewed  ──► advance (next steps past it)    │
│      outcome = escalated ──► already blocked, STOP (escalated)│
└─────────────────────────────────────────────────────────────┘
      │ (repeat until a stop condition)
      ▼
   summary  → optionally rdm-land (--land)
```

### The loop driver

Each iteration starts by asking rdm for the next actionable phase:

```bash
rdm next --roadmap <slug> --format json --project <proj>
```

The result discriminates on `result`:

- `phase` — work this phase (the JSON carries `stem`, `number`, `status`, and
  `difficulty`/`model` when assessed).
- `nothing` — no actionable phase remains; stop.
- `blocked-on-dependencies` — the roadmap depends on other roadmaps that are not
  yet complete (`unmet` lists them); stop.

`rdm next` is also the **termination oracle**. It returns the lowest-numbered
`not-started`/`in-progress` phase and **skips** `needs-review`, `reviewed`,
`done`, `blocked`, and `wont-fix`. So a reviewed phase is automatically stepped
over, and a *parked* (`blocked`) phase is stepped over too by the next run.

`rdm next` names the parked phases it stepped over. A `phase` answer carries
`parked`, the blocked phases that stand before that phase, and a `nothing` answer
carries it with every blocked phase of the roadmap. Each entry has `number`,
`stem` and, when one was recorded, `blocked_reason`. The key is absent when no
phase is parked. Claude's loop does not act on it: the next run steps over those
phases. pi's loop stops at them, so nothing is built on top of a parked phase
there until somebody has dealt with it.

### Interpreting a dispatch outcome

A phase is dispatched once. Rework happens inside the dispatch, so all the loop
ever sees per phase is the structured outcome it returns, one of two:

| Outcome | Phase state | Autopilot action |
|---------|-------------|------------------|
| `reviewed` | `reviewed` (`writesCompletion: true`; `rdm-land` marks it `done` after landing) | advance |
| `escalated` | already `blocked` (`[plan]`/`[code]`/`[replan]`) | stop the run — see "Budgets and stop conditions" |

Anything else is unrecognized: the phase is parked and the run stops.

### Context isolation

The loop invokes `rdm-estimate` and `rdm-dispatch-phase` through an `Agent`
subagent boundary rather than inline via the `Skill` tool. The `Skill` tool runs
in the loop's own conversation, so running those skills directly would
accumulate every phase's estimate, plan, plan-review, implementation, and
code-review detail in the loop context — growing it roughly quadratically over a
multi-phase run and diluting attention on later phases, even though the loop only
needs each phase's structured outcome to decide the next step. Dispatching each
phase as its own subagent keeps that detail inside the subagent; only the
`{roadmap, phase, outcome, summary, findings}` JSON crosses back. The loop's
retained state per iteration is therefore bounded: the latest `rdm next` result
and each returned outcome, nothing more. This is the same isolation
`rdm-dispatch-phase` applies one level down, where its planner, plan reviewer,
and implementer are separate subagents — the planner and reviewer seeded with
only the phase body, the implementer with the phase body and the approved plan
document.

## Budgets and stop conditions

What bounds the rework of a phase and what counts as an escalation are
defined once in [`docs/escalation-protocol.md`](./escalation-protocol.md) — the
single shared source the dispatch flow and this loop both apply. Autopilot does
not redefine them; it adds two run-level bounds on top:

- **Global step budget** — a cap on total phase dispatches per run, so a
  pathological roadmap can never loop forever.
- `--max-phases N` — a user-supplied bound applied the same way.

The loop stops when **any** of these holds:

- `rdm next` returns `nothing` (the roadmap is fully `reviewed`/`done`, or
  everything remaining is parked/terminal).
- `rdm next` returns `blocked-on-dependencies`.
- All remaining work is `blocked`/escalated.
- `--max-phases` or the global step budget is reached.
- **Any park** — an `escalated` OUTCOME, a repeatedly failing advance write, or an unrecognized OUTCOME — parks the
  phase `blocked` exactly as before, and the run now stops immediately with
  `stopReason: escalated`, naming the parked stem. On the shared per-roadmap
  worktree model a parked phase's commits stay on `roadmap/<slug>` underneath
  whatever a later phase would commit on top of them, so continuing past a
  park used to mean a later phase was implemented and reviewed on top of code
  already known to be defective. This was observed on 2026-09-22: a phase
  escalated with real defects and autopilot parked it and dispatched the next
  phase on top of it anyway. A park is now a hard stop, not a skip — see
  plan repo `plan/autopilot-stop-on-escalation` for the decision record.

## Recovering a crashed run

The per-phase unit is prose now, so a crashed *dispatch* is re-entered by
re-running the `rdm-dispatch-phase` skill against the same item; the phase's
persisted status and its plan/review documents are what carry state across the
gap. For the Workflow calls the orchestrator makes (plan review, code review),
the Workflow tool can relaunch a dead or crashed run instead of starting
over: pass the prior run's id back in as `resumeFromRunId`, alongside the
same `scriptPath`:

```
Workflow({ scriptPath: '.claude/workflows/rdm-wf-review-refute-fix.js', resumeFromRunId: '<prior runId>' })
```

Any `agent()` call whose `(prompt, opts)` are byte-unchanged from the crashed
run replays its cached result instead of re-dispatching a fresh subagent.
Four caveats govern whether that actually saves anything:

- **Stop the prior run first.** A still-running run cannot be resumed.
- **Same-session only.** `resumeFromRunId` resumes within the Claude Code
  session that produced it — a new session (e.g. tomorrow) cannot resume
  yesterday's `runId`. This is why cross-session resume is explicitly out of
  scope here (see below).
- **A cached result can itself be empty.** If the crashed agent produced
  nothing before dying, resuming replays that emptiness, not a usable
  result — read the run's `journal.jsonl` before assuming there is anything
  worth recovering.
- **Conservative prefix.** Resume replays only the LONGEST UNCHANGED PREFIX
  of the call sequence: the first edited-or-new call, and every call after
  it, all run live — not only the one that crashed. Savings depend entirely
  on where in the sequence the failure or edit sits, and should never be
  planned around as guaranteed.

Why this matters: autopilot run `wf_974e3812-817` died mid-flight against
this repo's own `workflow-token-reduction` roadmap having spent roughly 3.2M
subagent tokens. Its journal recorded 41 `started` entries against 32
`result` entries — 32 completed agents had a cached result available, and
only the 9 API-failed agents lacked one — yet the review was re-run from
scratch because nothing in the lane knew `resumeFromRunId` existed.

(The determinism this depends on — the reason `.claude/workflows/*.js`
scripts never call `Date.now()`/`Math.random()` — is explained in
[`docs/workflow-schemas.md`](workflow-schemas.md) § "The
`.claude/workflows/` convention".)

**Cross-session resume is out of scope here.** *(Historical: while the
per-phase unit was `rdm-wf-dispatch-phase.js`, the authored plan lived in an
`approvedPlanText` JS local that was never written to the plan repo, so it
survived only in that run's journal for the life of one session.)* The prose
orchestrator persists the plan as a real `plan/<slug>` document instead, so a
fresh dispatch tomorrow reads the approved plan back rather than re-authoring
it; what `resumeFromRunId` cannot carry across sessions is the review fan-out's
cached `agent()` results.

## Run modes

- `--max-phases N` — bounded run: dispatch at most `N` phases, then stop.
- `--plan-only` — dry-run the planning half: run each phase only through
  `rdm-dispatch-phase`'s plan gate and stop before implementation. Cheap plan
  vetting across a roadmap without writing any code.
- `--land` (opt-in, **default OFF**) — after the roadmap reaches `reviewed`,
  invoke the [`rdm-land`](specs/review/landing.md) skill to land the work to `main` with
  linear history. Without it, autopilot **never touches `main`**; it leaves every
  reviewed phase on the `roadmap/<slug>` branch for a human to land.
- `--models <preset>` — the run's model preset, forwarded unchanged to every
  `rdm-dispatch-phase` unit of the run (and likewise by `rdm-do`), which adds
  `--preset <preset>` to each of its model resolutions. Absent, nothing is added.

**Selecting a preset for a run.** By argument —
`/rdm-autopilot <slug> --models fable-build`, or
`/rdm-do <slug> <phase> --models fable` — which works inside a running session,
with no restart and no `rdm.toml` edit. Or by environment: launch the session with
`RDM_MODEL_PRESET=<name>`, which every resolve honours when no argument is given.
The argument wins for that run: it becomes `--preset`, the top of the precedence
chain in [`docs/model-profiles.md` § "Selecting a preset"](./model-profiles.md#selecting-a-preset).

Because the run is unattended, launch it with `--permission-mode auto` (or
`bypassPermissions` in a sandbox) so worktree edits, commands, and dispatched
subagents don't block on permission prompts.

## Summary and the batch queue

Every run — whatever stopped it — ends with a summary: the phases completed
this run, the tasks filed by the dispatched runs, and the escalations awaiting
the user, each tagged `plan`, `code` or `replan`. Since a park now stops the run, a
single run carries at most one escalation — the one that stopped it — plus
however many phases completed before it. "Batching" describes not
interrupting the user mid-phase for a routine decision, not accumulating
multiple parks across a run: the run still never raises a question
interactively, but it no longer keeps going past the first park to gather a
whole queue of them in one pass. Review the queue with:

```bash
rdm review blocked --project <proj>
rdm review blocked --project <proj> --format json
```

## Relation to the retired needs-review safety net

Autopilot is the **active driver** — it pushes a roadmap forward phase by phase.
Every Claude workflow lane that can produce a `needs-review` item actively runs the
canonical review (`.claude/workflows/lib/review.mjs`) before that lane's
finalize step returns: the prose orchestrator's code-review stage runs it inline and
returns a `reviewed`/`blocked` status as OUTCOME data — it persists no terminal
status itself (see ["History: the retired workflow twin"](#history-the-retired-workflow-twin)
above) — and autopilot's own advance/park steps persist that status directly
once dispatch-phase returns, and interactive `rdm-do`'s finalize invokes
`rdm-review` (the generated projection of the same canonical source) after the
human confirm gate. With nothing left unreviewed, the once-passive needs-review
Stop hook (Claude Code) and Pi `agent_end` extension — which only re-prompted
when an item was *left* in `needs-review` — have been retired as redundant;
`cli_loops::worktree_review::roadmap_worktrees_scope_pending_and_restamp`
(`rdm-cli/tests/cli_loops/worktree_review.rs`) drives
`rdm review pending` off directly-set rdm state (status/tags), never off a
specific driver, showing the scoping the retired hook depended on is
agnostic to whatever set that state, workflow or skill. The autopilot lane never marks an item done — the orchestrator's
review is an inline pipeline (not the `rdm-review` skill), and autopilot's
advance step writes only `--status reviewed`. `rdm-land` marks it `done` after
landing.

The [Codex phase-one manual lane](guides/codex-support.md) is an explicit exception:
it stops at `needs-review` for independent review handoff and has no stop-hook
reprompt or automatic review driver. The status remains supported; entering
it captures `review_sha` and `review_branch` from the invoking checkout.
Do not treat the absent hook as review approval or permission to land.

See also [`docs/escalation-protocol.md`](./escalation-protocol.md) for the
shared rule on what escalates, what retries, and how parked escalations are
recorded and resumed, and [Landing](specs/review/landing.md) and
[Pruning](specs/review/worktrees.md#pruning) for the landing tail (`rdm-land` + `rdm worktree
prune`) that integrates reviewed work into `main`.
