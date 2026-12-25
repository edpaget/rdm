# Estimator history eval — does a difficulty rating predict the outcome?

## The question

The difficulty estimator (`buildEstimatorPrompt` in
`.claude/workflows/lib/estimate.mjs`) rates each phase `trivial`, `easy`,
`moderate` or `hard` from its body, and the rating picks the model tier that
runs it. Until now nothing checked those ratings against how hard the work
actually turned out. The plan repo's git history goes back to 2026-03 and
records each item's outcome: plan-review rounds, code-review verdicts,
`needs-review` bounces, `blocked` parks and escalations. This eval turns that
history into a frozen corpus and scores a candidate estimator prompt by how
well its **blind** ratings of historical bodies rank their outcomes.

It is an analysis tool, not a gate. Its first use is to judge
`estimate-rater-judgment-prompt` against the current prompt on evidence.

## Data sources and the access rule

Everything is read through rdm-core, never by parsing plan-repo files:

- `VersionedStore::revisions_of` and `ops::history::{phase_history,
  task_history}` (also `rdm phase history` / `rdm task history`) give every
  committed revision of an item, parsed: the status, difficulty and body at
  each step. Archived roadmaps' phases join their live and archive paths.
- `io::PlansByItem`, `io::list_reviews` and
  `rdm_ext_runs::ops::list_runs` give plans, review verdicts and comments, and run
  units.
- With `--with-tokens`, `rdm_ext_runs::cost_report::cost_report` joins each roadmap's run
  records to Claude Code transcripts (`FsTranscriptSource::from_env`).

## The corpus

`rdm-measure mine-estimate-corpus` takes every phase (active and archived
roadmaps) and task whose status is `done`. For each:

- **Dispatch point**: the first revision whose status leaves `not-started`
  (`open` for a task). `dispatchSha` / `dispatchedAt` record it.
- **Pre-dispatch body**: the body at the nearest parsed revision before the
  dispatch point — what an estimator would have seen.
- **Recorded difficulty**: the difficulty the item carried at the dispatch
  revision (tasks have none).
- **Split**: `heldout` when the first byte of sha256(id) is divisible by 4
  (about a quarter), else `dev`. Deterministic, no RNG.

Items that cannot be placed honestly are counted in an `excluded` bucket,
never guessed: `wont-fix`, `no-pre-dispatch-revision` (created already
started, or history cut by a rename/renumber, since renames are not
followed), `pre-dispatch-unparseable`, `empty-pre-dispatch-body`,
`never-dispatched`, `collapsed-dispatch` (see below) and `exclusion-window`.
A `collapsed-dispatch` item is checked before the exclusion windows, because
its dispatch time is really its completion time.

**Collapsed dispatch.** Plan-repo commits are batched per session, so one
commit often holds several status changes. When the first revision that
leaves `not-started` / `open` is already `reviewed` or `done`, the start and
the finish were committed together: every `needs-review` → `in-progress`
bounce and every `blocked` park in between was never committed, and the
dispatch time is the completion time. Such an item's bounces and parks are
structurally zero, so ranking it beside items whose transitions were visible
would bias every per-era rho; it is excluded as `collapsed-dispatch`.

The frozen corpus is `tests/fixtures/estimate-history/corpus.jsonl`.

## The dispatch index

Claude Code deletes its local transcripts after `cleanupPeriodDays` (30 by
default), and they are the only record of what a dispatch cost by role. Two
commands keep that record:

```sh
slug() { printf '%s' "$1" | tr -c 'A-Za-z0-9' '-'; }

# 1. Copy every session into the archive. Never deletes; see
#    docs/bench/refuter-precision-corpus.md for what it does with a file it
#    already holds.
cargo run -q -p rdm-devtools --bin rdm-measure -- archive-transcripts \
  --to ~/rdm-transcript-archive --all-sessions \
  --exclude-project-slug "$(slug "$HOME/Projects/<a project to leave out>")"

# 2. Index what each dispatch unit cost.
cargo run -q -p rdm-devtools --bin rdm-measure -- index-dispatch \
  --archive ~/rdm-transcript-archive --project rdm \
  --out ~/rdm-bench/estimator/dispatch-index.jsonl
```

Run both weekly, which leaves room for a missed week or two before the 30 days
are over. To keep transcripts longer at the source, raise `cleanupPeriodDays`
in `~/.claude/settings.json`. Neither command runs on its own.

The refreshed index, and the indexes and corpora of projects other than rdm,
live in `~/rdm-bench/estimator/`, outside any git repo. Only rdm's own index is
checked in, frozen as
`tests/fixtures/estimate-history/dispatch-index.jsonl` with the corpus that was
mined with it.

`--project` is repeatable and comma-separated. `--concurrency` (default 4) is
how many sessions are read at once; each is held in memory whole.

Each line is one dispatch unit: its project, run, unit, item, attempt, outcome,
start and end; `tokens`; the usage of each role (agents, requests, input,
output, cache writes and cache reads); the `planner` and `implementer`
profiles; when the first implementer was launched; and, for each implementer
the main session launched, its model, effort, `peakContextTokens` (the largest
input + cache write + cache read of any one request) and whether its context
was `compacted`. It holds identifiers, counts and timestamps only. Prompts and
descriptions are read to tell the roles apart, and are never stored.

`tokens` is input + output over every role but `rater`. That is the figure `rdm
cost report` gives for the unit, except that the report leaves out a Workflow
agent that ended in an error and the index counts it under its role.

### Matching units to transcripts

A unit is identified by its project, run id, unit and attempt. What a session
spent belongs to it when the run names that session and the spend falls in the
unit's `[started, ended)` window: an agent by the main-transcript line that
launched or returned it, the main session request by request. This is the rule
of [`rdm cost report`](run-accounting.md#cost-report-joining-runs-to-spend),
applied to the runs of tasks as well. No label takes part in it.

A rater is the exception, because it runs before the unit starts. It is matched
by item, from the roadmap its Workflow was given and the phase its label names,
and goes to that item's first unit that started after it.

A unit that does not match has no record. It is counted on stderr, per project,
under one reason:

| Reason | Meaning |
|---|---|
| `no-session-uuid` | the run names no session |
| `session-not-archived` | the archive does not hold the session |
| `unit-incomplete` | the unit has no end, so its window would take in later work |
| `no-spend-in-window` | the session is archived but nothing was spent in the window, for example because its main transcript is cut short |

So a unit that is in the index had its tokens observed. The same summary counts
the raters whose item has no indexed unit after them, the agents no line of
their main transcript launched, and the agents of unknown role.

### Roles

| Role | Agents |
|---|---|
| `orchestrator` | the main session |
| `planner` | an agent whose prompt names a planner or plan reviser, or asks for the implementation plan |
| `implementer` | an agent whose prompt names an implementer or asks to implement; rework included |
| `plan-reviewer` | the agents of `rdm-wf-plan-review` |
| `code-reviewer` | the agents of `rdm-wf-review-refute-fix` |
| `rater` | the agents of `rdm-wf-estimate` |
| `other` | everything else |

For a planner or an implementer, the first of these words in the opening 200
characters of the prompt decides, else the first in the agent's description. An
agent launched by another agent takes the role of the one the main session
launched.

A planner's or implementer's model and effort come from the first `plan` or
`implement` round of the run record (`source: "run-round"`), else from the
agent's own transcript (`source: "transcript"`). The two spell a model
differently: a round holds what rdm asked for (`opus`), a transcript what
answered (`claude-opus-5-6`). Both are kept as recorded.

The transcript format is an undocumented internal of Claude Code and may
change. The tests write the lines themselves, so only building a real index
shows that it still reads.

## Outcome and burden

| Field | Meaning |
|---|---|
| `planReviewRounds` / `planChangesRequested` | Reviews of the item's implementation plans that carry a verdict / of those, `request-changes` |
| `supersededPlans` | The item's plans that ended `superseded` |
| `codeReviewRounds` / `codeChangesRequested` | Change reviews whose `implements` is one of the item's plans; for an item with no plan, document reviews of the item itself |
| `blockingFindings` | Comments on the counted `request-changes` reviews (review comments carry no severity; a comment on a request-changes review is a surviving gating finding) |
| `reviewBounces` | `needs-review` → `in-progress` transitions after dispatch |
| `parks` | Entries into `blocked` after dispatch |
| `escalations` | Run units for the item with outcome `escalated` |
| `dispatchAttempts` | The highest run-unit attempt, when a run recorded one |
| `verifyFailures` | Always `null`: verify-gate failures are not recorded in plan data |
| `tokens` | Input + output tokens from `cost report`, with `--with-tokens` |

**burden = planChangesRequested + codeChangesRequested + reviewBounces +
2 × (parks + escalations).** The components stay in the corpus and in every
report, so a different weighting is a pure recomputation.

## Eras

Analysis happens within an era, never across: the models and the review
pipeline changed between them.

| Era | Dispatched | Boundary |
|---|---|---|
| `pre-tier` | before 2026-06-22T20:36:22-05:00 | source commit 39045060 added phase difficulty and model tiers (authored 2026-06-19, committed 2026-06-22; the committer date is used) |
| `tier` | until 2026-09-23T23:23:28-05:00 | source commit 657110cc resolved tiers to per-host model + effort profiles |
| `effort` | from then on | |

The boundaries are `TIER_ERA_START` / `EFFORT_ERA_START` in
`rdm-devtools/src/measure/estimate_history/miner.rs`.

## Exclusion windows

Items dispatched inside a window of a known review-pipeline bug are excluded,
because their outcome measures the bug. The checked-in windows are
`tests/fixtures/estimate-history/exclusions.json`; more can be passed with
`--exclude-window <from>..<to>`.

| Window | Reason | Citation |
|---|---|---|
| 2026-09-22T00:00-05:00 .. 2026-09-23T09:00:42-05:00 | The changelog reviewer graded each commit of a review range instead of its net entry, so a correction later in the same range still gated. The per-commit rule existed from source commit c330a8e0 (2026-07-20), but excluding that whole span would remove most of the `tier` era; only the window where it was observed gating is excluded. Fixed by 48363929. | `rdm:task/changelog-reviewer-grades-the-range` |

## Stated gaps

- **Collapsed dispatches are excluded, not measured.** 130 finished items
  (76 tasks and 48 phases of the previous corpus, plus 6 that had fallen in
  the exclusion window) went from `not-started` / `open` straight to
  `reviewed` or `done` in one commit, so their in-flight transitions are
  unobservable. Most finished tasks are in this bucket (33 tasks remain in
  the corpus), and it leans to the `tier` era (97 of the 124 removed
  corpus items). None of the removed items had a non-zero burden from their
  reviews or runs either, so the exclusion does not remove known rework.

- **Verify failures are unrecorded** in plan data, so they are not in the
  burden.
- **Tokens** exist only where `cost report` can join a roadmap run to a
  transcript: transcripts are kept from 2026-11 on, and task-targeted runs
  are not covered. Everything else has `tokens: null`.
- **Renamed or renumbered phases** lose their history before the rename and
  land in `no-pre-dispatch-revision`.
- **Infrastructure parks.** Before `infra-failure-must-not-persist-blocked`
  is fixed, a harness or API failure could be persisted as `blocked`; such
  parks inflate the burden and are not separable from real ones. That bug is
  still open, so no window can be drawn.
- **Difficulty is often recorded after dispatch.** Many historical phases
  were estimated late or in bulk, so the reference rho (recorded difficulty
  vs burden) covers only the rated items that had a difficulty at dispatch.

## Scoring a candidate

```sh
# 1. Prompts (no spend). Defaults: the frozen corpus, the held-out split, the
#    current estimate.mjs. A candidate is a copy with an edited
#    buildEstimatorPrompt.
cargo run -q -p rdm-devtools --bin rdm-measure -- estimate-eval prompts \
  --estimator-lib /path/to/candidate-estimate.mjs --out prompts.jsonl

# 2. Rate (COST: one rater call per prompt). The prompt arrives on stdin; the
#    rater runs in an empty temporary directory with RDM_ROOT/RDM_PROJECT
#    removed. Disable tools so it cannot look anything up.
cargo run -q -p rdm-devtools --bin rdm-measure -- estimate-eval rate \
  --prompts prompts.jsonl --concurrency 4 --out ratings.jsonl \
  --rater-cmd 'claude -p --model opus --effort low --output-format json --tools ""'

# 3. Score (pure, free, repeatable).
cargo run -q -p rdm-devtools --bin rdm-measure -- estimate-eval score \
  --ratings ratings.jsonl --format markdown
```

`rate` reads the `difficulty` from a `claude -p --output-format json`
envelope (the last `StructuredOutput` input, else the `result` text) or from
bare JSON. A failed call or an answer outside the four ratings is recorded as
`difficulty: null` and counted as ungraded, never coerced.

`score` reports, per era: the rated and ungraded counts; Spearman's rho
(average ranks for ties) of the rating against the burden, and against tokens
where they exist; the **reference** rho of the recorded difficulty against
the burden over the same rated items; and the misrated tails —
**underrated** (rated `trivial`/`easy`, burden at or above the era's
nearest-rank 75th percentile and above zero) and **overrated** (rated `hard`,
burden zero, no parks or escalations). The tails are the anchor material for
`estimate-rater-judgment-prompt`.

## Baseline

The current prompt (`estimate.mjs` at this commit), run once over the
held-out split: 143 items, under the 150-item budget, so no sub-sample was
taken. The corpus was later re-mined with the `collapsed-dispatch` exclusion,
which removed 32 of those items; their ratings were dropped from the ratings
file and the remaining 111 re-scored, with no new rater call. Every held-out
item of the re-mined corpus kept its rating (the re-mine's only new items,
two tasks finished in between, fell in the dev split). Rater: `claude -p
--model opus --effort low --output-format json --tools ""` (concurrency 4). `rdm model resolve` has no estimate step, so the
opus tier the estimate lane runs on was named directly. Every answer parsed;
of the 111 kept: 1 trivial, 19 easy, 53 moderate, 38 hard, 0 ungraded.

The ratings are committed as
`tests/fixtures/estimate-history/baseline-ratings.jsonl` and their score as
`tests/fixtures/estimate-history/expected/baseline-score.json`, which a golden
test regenerates from those two files and the frozen corpus. **Everything
below this paragraph is pasted verbatim from the same scoring, rendered as
Markdown** (`estimate-eval score --ratings
tests/fixtures/estimate-history/baseline-ratings.jsonl --format markdown`),
so the doc and the golden JSON come from one run; re-run that command to
check it.

Corpus as mined (`--with-tokens`, the checked-in exclusions): 374 items
(pre-tier 55, tier 233, effort 86; dev 263, held-out 111; 341 phases, 33
tasks); excluded: 152 `wont-fix`, 130 `collapsed-dispatch`, 127
`no-pre-dispatch-revision`, 8 `exclusion-window`.

### Reading it

- The burden is zero for 306 of 374 items, so every P75 is 0 and the
  correlations rest on a small number of reworked items. Treat the rho values
  as weak evidence, not a ranking of prompts that differ slightly.
- Within each era the current prompt's rho against the burden is near zero
  (pre-tier -0.02, tier 0.11, effort -0.06). In the `effort` era the
  historical recorded difficulty ranks *inversely* with burden (-0.34 over
  24 items); the current prompt does not repeat that.
- The token signal exists for 8 held-out items only (all `effort` era); its
  0.87 is not evidence of anything at that n.
- The **overrated** tail is large: most `hard` ratings landed on items that
  went through with no rework. It is the main anchor material for
  `estimate-rater-judgment-prompt`.

### Score

Ratings: 111 (0 with no corpus item).

| Era | n rated | n ungraded | rho(rating, burden) | reference rho(recorded, burden) (n) | rho(rating, tokens) (n) | P75 burden |
|---|---|---|---|---|---|---|
| pre-tier | 18 | 0 | -0.0248 | n/a (0) | n/a (0) | 0 |
| tier | 69 | 0 | 0.1054 | 0.1547 (51) | n/a (0) | 0 |
| effort | 24 | 0 | -0.0563 | -0.3416 (24) | 0.8660 (8) | 0 |

#### pre-tier: underrated (rated trivial/easy, burden >= P75)

_None._

#### pre-tier: overrated (rated hard, zero burden)

| Project | Item | Rating | Recorded | Burden | Plan CR | Code CR | Bounces | Parks | Escalations |
|---|---|---|---|---|---|---|---|---|---|
| rdm | `phase/agent-worktree-runs/phase-1-worktree-lifecycle` — rdm worktree lifecycle (project-repo create/list/remove) | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/agent-worktree-runs/phase-4-pi-auto-review-extension` — Pi auto-review TypeScript extension + agent-config wiring | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/decouple-and-decompose/phase-2-decouple-git-from-core` — Move git-porcelain errors and VCS verbs out of core | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/decouple-and-decompose/phase-3-pull-index-regen-into-core` — Make INDEX regeneration a core post-condition | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/decouple-and-decompose/phase-4-core-request-types-for-clear-flags` — Core BodyUpdate/TagsUpdate/PriorityUpdate request types | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/rdm-tui/phase-3-phase-detail` — Phase and task detail screens with markdown rendering | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |

#### tier: underrated (rated trivial/easy, burden >= P75)

| Project | Item | Rating | Recorded | Burden | Plan CR | Code CR | Bounces | Parks | Escalations |
|---|---|---|---|---|---|---|---|---|---|
| rdm | `phase/plan-review-engine-hardening/phase-10-fix-stale-plan-review-model-omission-comment` — Update lib/review.mjs's stale 'plan-review passes no findModel' comment | easy | easy | 2 | 0 | 0 | 0 | 1 | 0 |
| rdm | `phase/review-state-surface-consistency/phase-6-roadmap-status-ignores-review-states` — Roadmap status computation ignores needs-review/reviewed phases | easy | easy | 1 | 0 | 0 | 1 | 0 | 0 |

#### tier: overrated (rated hard, zero burden)

| Project | Item | Rating | Recorded | Burden | Plan CR | Code CR | Bounces | Parks | Escalations |
|---|---|---|---|---|---|---|---|---|---|
| rdm | `phase/agent-orchestrated-dispatch/phase-18-change-review-anchor-and-gate-edge-cases` — Change-review anchoring, drift counting and gate error contracts have unhandled edge cases | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/agent-orchestrated-dispatch/phase-20-close-source-read-and-persist-defects` — Close the confirmed change-review source-read and persist-ladder defects | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/autonomous-roadmap-execution/phase-6-autonomous-roadmap-loop` — Autonomous roadmap loop (autopilot) | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/backlog-grooming/phase-3-merge-and-retire` — Merge duplicate tasks and retire outdated ones with provenance | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/bound-review-fan-out/phase-5-collapse-always-on-finders` — Collapse the always-on plan finders into one agent; record why code mode cannot follow | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/codex-agent-support/phase-1-codex-platform-prose-lane` — Codex platform, portable skills, and repository bootstrap | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/codex-agent-support/phase-2-codex-orchestration-spike` — Spike: Codex execution against the canonical orchestration architecture | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/core-api-ergonomics/phase-2-consolidate-phase-estimate-core-entry` — Consolidate phase create/update + estimate into a single core entry point | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/dispatch-dev-discipline/phase-2-reviewed-requires-clean-worktree` — Reviewed requires a clean worktree: commit what the review produced | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/fix-worktree-review-firing/phase-6-dispatch-and-triggers` — Dispatch + triggers for the one-worktree model | hard | - | 0 | 0 | 0 | 0 | 0 | 0 |

#### effort: underrated (rated trivial/easy, burden >= P75)

| Project | Item | Rating | Recorded | Burden | Plan CR | Code CR | Bounces | Parks | Escalations |
|---|---|---|---|---|---|---|---|---|---|
| rdm | `phase/retire-done-lines/phase-2-remove-emacs-done-line` — Remove the Emacs done-line commands and commit-buffer offer | easy | easy | 1 | 1 | 0 | 0 | 0 | 0 |

#### effort: overrated (rated hard, zero burden)

| Project | Item | Rating | Recorded | Burden | Plan CR | Code CR | Bounces | Parks | Escalations |
|---|---|---|---|---|---|---|---|---|---|
| rdm | `phase/code-as-linkable-target/phase-3-total-anchor-links` — Stored comments keep their degradation reason and intended path | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/code-as-linkable-target/phase-4-reverse-lookup-from-code` — Reverse lookup: what annotates this code location | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/consolidate-review-findings/phase-3-semantic-consolidator-agent` — Add the semantic consolidator agent to buildReviewPipeline | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/emacs-integration/phase-1-core-resolver-runner` — Pure core: context resolver, argv builder, async JSON runner | hard | moderate | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/emacs-integration/phase-7-review-display-resolution` — Review display: overlays, the requests queue, resolution, and the revision handoff | hard | moderate | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/emacs-workaround-removal/phase-4-search-list-tree` — Search, tree and list: multi-type search, structured hits with status, status filters and roadmap progress | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/line-range-review-anchors/phase-2-line-range-anchor` — Line-range anchors for document reviews | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/model-effort-profiles/phase-6-thread-effort-through-the-lane` — Thread the resolved effort to every lane agent | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
| rdm | `phase/scbench-maintainability-benchmark/phase-8-clean-interrupt-teardown` — Stop a run cleanly on interrupt | hard | hard | 0 | 0 | 0 | 0 | 0 | 0 |
