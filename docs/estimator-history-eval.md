# Estimator history eval — does a difficulty rating predict the outcome?

## The question

The difficulty estimator (`buildEstimatorPrompt` in
`.claude/workflows/lib/estimate.mjs`) rates each phase `trivial`, `easy`,
`moderate` or `hard` from its body, and the rating picks the model tier that
runs it. Until now nothing checked those ratings against how hard the work
actually turned out. The plan repo's git history goes back to 2026-03 and
records each item's outcome: plan-review rounds, code-review verdicts,
`needs-review` bounces, `blocked` parks and escalations. This eval turns that
history into a corpus and scores a candidate estimator prompt by how
well its **blind** ratings of historical bodies rank their outcomes.

It is an analysis tool, not a gate. Its first use was to judge a new
estimator prompt against the current one on evidence. [The current one
stays](#the-decision), and also after [a formula](#formulas) was judged.

## Data sources and the access rule

Everything is read through rdm-core, never by parsing plan-repo files:

- `VersionedStore::revisions_of` and `ops::history::{phase_history,
  task_history}` (also `rdm phase history` / `rdm task history`) give every
  committed revision of an item, parsed: the status, difficulty and body at
  each step. Archived roadmaps' phases join their live and archive paths.
- `io::PlansByItem`, `io::list_reviews` and
  `rdm_ext_runs::ops::list_runs` give plans, review verdicts and comments, and run
  units.
- With `--dispatch-index`, the [dispatch index](#the-dispatch-index) gives a
  unit's tokens, profiles and implementation start.
- With `--with-tokens`, `rdm_ext_runs::cost_report::cost_report` joins the run records
  of each roadmap with a unit the index lacks to Claude Code transcripts
  (`FsTranscriptSource::from_env`).

## The corpus

A plan repo can be private, and a corpus quotes it: bodies, plans and reviews.
So a real corpus stays [outside the repo](#where-the-real-data-is), and this
document gives counts and scores only. The command is under
[Reproducing the figures](#reproducing-the-figures).

`--project` is repeatable and comma-separated: one run mines several projects.
Every record names its `project`, and a record is identified by project and id
together, here and in the ratings. `--concurrency` (default 6) is how many
histories are read at once. It changes no result.

`rdm-measure mine-estimate-corpus` takes every phase (active and archived
roadmaps) and task whose status is `done`. For each:

- **Dispatch point**: the first revision whose status leaves `not-started`
  (`open` for a task). `dispatchSha` / `dispatchedAt` record it.
- **Pre-dispatch body**: the body at the nearest parsed revision before the
  dispatch point — what an estimator would have seen.
- **Recorded difficulty**: the difficulty the item carried at the dispatch
  revision (tasks have none).
- **Implementation start**, the approved **plan** and its review **rounds** as
  they stood then: see [When implementation began](#when-implementation-began).
- **Planner** and **implementer**: the model and effort of the item's first
  unit that names one, by the rule of [Roles](#roles).
- **Split**: `heldout` when the first byte of sha256(id) is divisible by 4
  (about a quarter), else `dev`. Deterministic, no RNG.

Items that cannot be placed honestly are counted in an `excluded` bucket,
never guessed: `wont-fix`, `no-pre-dispatch-revision` (created already
started, or history cut by a rename/renumber, since renames are not
followed), `pre-dispatch-unparseable`, `empty-pre-dispatch-body`,
`never-dispatched`, `collapsed-dispatch` (see below), `exclusion-window` and
`excluded-item`.
A `collapsed-dispatch` item is checked before the exclusion windows, because
its dispatch time is really its completion time.

**Collapsed dispatch.** Plan-repo commits are batched per session, so one
commit often holds several status changes. When the first revision that
leaves `not-started` / `open` is already `reviewed` or `done`, the start and
the finish were committed together: every `needs-review` → `in-progress`
bounce and every `blocked` park in between was never committed, and the
dispatch time is the completion time. Such an item's bounces and parks are
structurally zero, so ranking it beside items whose transitions were visible
would bias every score; it is excluded as `collapsed-dispatch`.

Stderr gets a JSON summary of counts: per project and era the items mined,
those with any rework or park (a burden above zero) and those with tokens; per
project the splits, the sources of the implementation start, the plans recorded
and the reasons for the others, the stages observed, and the exclusions. It
also tells which [exclusions matched
nothing](#exclusions-that-match-nothing). It names no item.

## When implementation began

A record must hold only what an estimate made at that moment could have seen.
So `implementationStart` is `{ at, source }` by the first of these that is
known, each chosen so that it is not too late:

1. `dispatch-index`: when the first implementer of the item's **earliest** unit
   was launched. If the index lacks that unit, or no implementer was launched
   in it, a later unit is not used, because its implementer may be a rework.
2. `plan-approval`: when one of the item's plans was first approved. Not the
   last approval, which may follow the implementation.
3. `dispatch`: the dispatch revision, for an item without a plan.

It is `null` for an item whose plan was never approved and that the index does
not cover.

The index knows only recorded runs. If an item was first implemented outside
one and later reworked in a recorded run, its start is the rework's, which is
too late: the record can then hold a plan and reviews that no estimate made
before the implementation could have seen.

**Plan.** Of the item's plans approved by then, `plan` holds the one approved
last: its slug, when it was approved, and its text at the last revision
committed by then. When it is `null`, `planAbsent` says why: `no-plan`,
`not-approved` (by then) or `not-committed` (approved, but first committed only
afterwards).

**Rounds.** `planRounds` holds every review of any of the item's plans
submitted by then, oldest first: its id, plan, time, verdict, summary and
comments. Replies, comment statuses and applied commits are left out, because
they are written later.

## The dispatch index

Claude Code deletes its local transcripts after `cleanupPeriodDays` (30 by
default), and they are the only record of what a dispatch cost by role.
`archive-transcripts` copies every session into an archive and never deletes
one; [its document](guides/refuter-benchmark.md#1-archive-the-transcripts) says what it does with
a file it already holds. `index-dispatch` then writes what each dispatch unit
cost. Both commands are under
[Reproducing the figures](#reproducing-the-figures).

Run both weekly, which leaves room for a missed week or two before the 30 days
are over. To keep transcripts longer at the source, raise `cleanupPeriodDays`
in `~/.claude/settings.json`. Neither command runs on its own.

The index names the plan repo's items and runs, so it too stays
[outside the repo](#where-the-real-data-is).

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
spent belongs to it when the run has that session as its `session_uuid` and the
spend falls in the unit's `[started, ended)` window: an agent by the
main-transcript line that launched or returned it, the main session request by
request. This is the rule of
[`rdm cost report`](specs/lane/roadmap-costs.md#joining-runs-to-spend), applied
to the runs of tasks as well. No label takes part in it.

A rater is the exception, because it runs before the unit starts. It is matched
by item, from the roadmap its Workflow was given and the phase its label names,
and goes to that item's first unit that started after it.

A unit that does not match has no record. It is counted on stderr, per project,
under one reason:

| Reason | Meaning |
|---|---|
| `no-session-uuid` | the run has no `session_uuid`, as when it was driven from pi |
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

A Workflow is known by its name, with or without a plugin prefix
(`rdm:rdm-wf-estimate`).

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
| `tokens` | Input + output tokens of the item's units: see [Tokens](#tokens) |

**burden = planChangesRequested + codeChangesRequested + reviewBounces +
2 × (parks + escalations).** The components stay in the corpus, so a
different weighting is a pure recomputation.

### Planning and implementation outcomes

`outcome` covers the whole item. `planning` and `implementation` say how each
stage went: its review rounds, changes requested, blocking findings, bounces,
parks, escalations and burden, by the same weights.

A stage is `observed` when it has a submitted review. Without one, `observed`
is `false` and `burden` is `null`: how it went is unknown, which is not the
same as clean.

- Planning counts the plan reviews submitted by the implementation start, or
  all of them when that is unknown. A review of a plan revised later is in
  neither stage.
- Implementation counts the code reviews and the bounces. For an item with no
  plan, a review of its own document counts when it was submitted after the
  dispatch.
- A park or an escalation goes to planning when it came before the
  implementation start, and to implementation otherwise. When the start is
  unknown it is in neither.

### Tokens

A unit's tokens are the index's when the unit is in it, and otherwise, with
`--with-tokens`, what `rdm cost report` attributes to it from the transcripts
still on disk. That join covers complete units of roadmap runs only. A unit
nothing was seen to spend in has no value. The item's `tokens` is the sum over
its units that have one, and `null` when none has. `dispatchUnits` and
`dispatchUnitsWithTokens` show when the sum is partial.

## Eras

Analysis happens within an era, never across: the models and the review
pipeline changed between them.

| Era | Dispatched | Boundary |
|---|---|---|
| `pre-tier` | before 2026-06-22T20:36:22-05:00 | source commit 39045060 added phase difficulty and model tiers (authored 2026-06-19, committed 2026-06-22; the committer date is used) |
| `tier` | until 2026-09-23T23:23:28-05:00 | source commit 657110cc resolved tiers to per-host model + effort profiles |
| `effort` | from then on | |

The boundaries are `TIER_ERA_START` / `EFFORT_ERA_START` in
`rdm-devtools/src/measure/estimate_history/miner.rs`: when rdm's own source
changed. The users of another plan repo got those versions later, so give its
boundaries with `--tier-era-start` and `--effort-era-start` (RFC 3339). The
`tier` era must begin before the `effort` era.

## Exclusion windows

Items dispatched inside a window of a known review-pipeline bug are excluded,
because their outcome measures the bug. `--exclusions` reads them from a JSON
list of `{ from, to, reason, citation }`; more can be passed with
`--exclude-window <from>..<to>`.

rdm's corpus has one window, of about a day and a half in the `tier` era, when
a review-pipeline bug fixed by source commit 48363929 forced rework. It
excludes 8 items.

## Excluded items

An item whose record is not wanted, such as one whose text names another
project's work, is left out whole by an entry `{ project, item, reason }` in
the same file, and counted as `excluded-item`. Mined text is never edited
instead.

### Exclusions that match nothing

An entry with a misspelt id, or one whose phase was renamed, would leave its
item in the corpus without a word. So the summary on stderr has
`unmatchedExclusions`: the `count` and the `positions` of the entries that
matched nothing in this run. Those are the items that none of the mined
projects has (finished or not), and the windows in which no item that could be
mined was dispatched. Entries are counted from 1 in the order of the file, with
the `--exclude-window` ones after them. An entry for a project the run does not
mine is among them.

## Two targets

A rating can predict how an item's planning went, and how its implementation
went. The two are scored apart, over different items and with nothing summed
between them, so that a prompt can be adopted for one and not for the other.

| | An item is eligible when | Burden | Effort read from |
|---|---|---|---|
| `planning` | `planning.observed` | `planning.changesRequested + outcome.supersededPlans` | `planner.effort` |
| `implementation` | `implementation.observed` and its `plan` is recorded | `implementation.burden` | `implementer.effort` |

**Rework** is a burden above zero, so the two outcomes scored, whether there
was rework and how much, never disagree.

The planning burden is made from its parts, because `planning.burden` also
counts parks and escalations, which are not rework of the plan. An
implementation without a recorded plan is left out for every prompt: a prompt
that reads the plan could not rate it, and a comparison needs the same items on
both sides.

## Project groups

Prompts are tuned on some projects, and some projects are held out whole. Which
is which follows from the corpora's counts alone, before anything is rated.
Over the eligible items of both splits:

1. rdm is always a tuning project.
2. Another project *qualifies* when it has at least 5 items with rework and 5
   without, for **each** target.
3. Of those that qualify, the one with the most rework items over both targets
   is a tuning project too. On a tie it is the one with more items, then the
   one whose label comes first. It gives the comparison most of its pairs.
4. Every other project that qualifies is held out whole, for both targets.
5. A project that does not qualify is in neither group and is not used.

```sh
cargo run -q -p rdm-devtools --bin rdm-measure -- estimate-eval select \
  --corpus ~/rdm-bench/estimator/corpus.jsonl \
  --corpus ~/rdm-bench/estimator/corpus-other-projects.jsonl \
  --projects ~/rdm-bench/estimator/study/projects.json \
  --out tests/fixtures/estimate-history/heldout-projects.json
```

`--projects` is a local JSON object that maps each project's name to its label,
as in the [Coverage](#coverage) table. Every output has the labels only, and a
project without one is refused. `rdm` needs none.

For the corpora mined on 2026-12-24 the rule gives these groups, which
`heldout-projects.json` records. The counts are eligible items with and without
rework:

| Project | Planning | Implementation | Group |
|---|---|---|---|
| rdm | 32 / 217 | 52 / 196 | tuning |
| A | 65 / 275 | 87 / 252 | tuning, with the most rework |
| B | 7 / 32 | 14 / 25 | held out |
| C | 1 / 22 | 4 / 19 | left out |
| D | 1 / 10 | 2 / 9 | left out |

By split and [stratum](#strata-and-weights):

| Stratum | Planning, dev | Planning, held out | Implementation, dev | Implementation, held out |
|---|---|---|---|---|
| A/effort | 52 / 206 | 13 / 69 | 65 / 192 | 22 / 60 |
| rdm/effort | 13 / 144 | 10 / 46 | 27 / 129 | 8 / 48 |
| rdm/tier | 6 / 21 | 3 / 6 | 12 / 15 | 5 / 4 |
| B/effort | none | 7 / 32 | none | 14 / 25 |

No stage was observed in rdm's `pre-tier` era or in B's `tier` era, so neither
gives a stratum. On held-out `rdm/tier` is too small for an interval of its
own. It still enters the combined value, with little weight.

## Statistics

Everything here is computed for one target at a time.

### The rating of an item

The ratings count 0 (`trivial`) to 3 (`hard`). An item's rating is the median
of its k repeats, for an even number of ratings the mean of the middle two; k
is the largest repeat in the ratings file. A repeat can be ungraded: an item
counts when more than half of its k repeats have a rating.

### Agreement

How well the repeats of an item agree says how much of a rating is chance. Over
the items with at least two rated repeats, for each stratum and for all:

- **Equal pairs**: the share of an item's pairs of repeats that are equal, on
  average over the items.
- **All equal**: the share of the items whose repeats are all equal.
- **Levels apart**: the distance between the repeats of a pair, on average over
  an item's pairs and then over the items.

### AUC and rho

The **AUC** is the probability that an item with rework is rated above an item
without, a tie counting half: 0.5 is chance and 1 is a perfect order. It is the
primary outcome. It is undefined without at least one item of each kind.

**Rho** is Spearman's rank correlation of the rating with the burden, ties
sharing their average rank. It is undefined for fewer than 3 items, or when all
have the same rating or the same burden. It is secondary, and given for each
stratum only.

### Strata and weights

A **stratum** is one project in one era. Projects differ in how strictly and
how often they were reviewed, so items are compared only within a stratum and
never pooled.

The combined AUC, and the combined difference between two ratings, is the mean
over the strata, each weighted by its number of (rework, no rework) pairs of
items. A stratum without both kinds has no AUC and no weight, and is listed.

### Bootstrap

An interval is the 2.5th to the 97.5th percentile of 10,000 bootstrap draws.

- What is resampled, with replacement and within the stratum, is the
  **roadmap**; a task is a unit of its own. The items of one roadmap are not
  independent: the intraclass correlation of implementation rework in the
  tuning projects is 0.12, and of planning rework 0.02. Resampling items would
  make the intervals too narrow.
- The draws are paired: one resample gives the candidate's value, the
  baseline's and their difference.
- In a combined draw a stratum is weighted by the pairs it has in that draw, so
  one that lost a kind drops out by itself.
- Each stratum has a random stream of its own, seeded from the names of the
  target and the stratum. The same input gives the same intervals, and another
  stratum moves none of them.

There is no interval (`n/a`) when the statistic is undefined in more than 5% of
the draws, or when there are fewer than 5 items with rework or 5 without: with
2 to 4 the draws take only a few values, and an interval could exclude zero by
accident. For the combined figures the items of the strata combined count.

### Minimum detectable effect

`(1.960 + 0.842) x SE` of the combined difference is the true difference that
these items would show with 80% power at two-sided 5%. SE is the standard
deviation of the draws. A smaller difference will most likely not be shown,
which is not evidence that there is none.

For one rating alone the SE of its own combined AUC is used. It equals the SE
of a difference when the two ratings correlate at 0.5 and vary alike. The
effect is `n/a` when there is no SE or it is zero.

### Comparing with a baseline

With a baseline, both ratings are scored on the same items: those that both
have a rating for. Those that only one side has are counted as `uncompared`.
`ungraded` counts the eligible items without a rating of the side scored,
whether they were never rated or too many of their repeats failed.

### Effort and size

Both only describe, and decide nothing.

**Effort.** The combined AUC over the items whose agent was given each effort
level (`low` to `max`, or `unknown`), with the strata kept apart as above. An
agent given more effort may need less rework, which would hide a good rating.
The counts are of all items of the level, also of strata without an AUC.

**Size.** Rho of the median size rating with the largest context
(`peakContextTokens`) any implementer of the item's earliest indexed unit
worked in, for each stratum. It is there only when the ratings have sizes and a
[dispatch index](#the-dispatch-index) is given.

## The decision rule

The rule says whether a candidate takes the place of the baseline. It was
written before any rating of this study. It applies to each target on its own,
and only to the [held-out set](#the-held-out-set-and-its-ledger). Every
difference is the candidate's AUC minus the baseline's on the same items. The
answer is `adopt` when all of these hold, and `keep` otherwise:

1. `combined-better`: the interval of the combined difference over the tuning
   projects' held-out items lies entirely above 0.
2. `no-stratum-worse`: no interval of one of their strata lies entirely below
   0.
3. `heldout-projects-not-worse`: the combined interval over the held-out
   projects does not lie entirely below 0.

The values are compared unrounded. Without an [interval](#bootstrap) the first
condition fails, because a better candidate has to be shown. The two others
then count as met. Every condition without an interval is named as untested, in
the output and in the ledger, and every condition that fails is printed with
its difference and interval.

`keep` means that the candidate was not shown to be better, not that it is no
better. The [minimum detectable difference](#minimum-detectable-effect) is
printed beside the decision for that reason.

### What the rule can show

The held-out set has enough items to show a large effect only. This was
simulated before any rating: the whole rule, 3,000 times for each case and
target, on the real held-out items and their outcomes with invented ratings.
The two raters' item medians correlate at 0.5, and 20% of the variance of a
single rating is noise between calls. How often the rule adopts, with 95%
intervals:

| Candidate | Planning | Implementation |
|---|---|---|
| as good as the baseline | 2.9% [2.4, 3.6] | 2.9% [2.3, 3.5] |
| as good, and both unrelated to the outcome | 2.8% [2.3, 3.5] | 2.3% [1.9, 2.9] |
| as good, with ratings clustered by roadmap | 3.4% [2.8, 4.1] | 2.8% [2.3, 3.5] |
| better by 0.10 (AUC 0.75 against 0.65) | 45.6% [43.9, 47.4] | 52.2% [50.4, 54.0] |
| better by 0.20 | 98.0% [97.5, 98.5] | 98.8% [98.4, 99.2] |

So a candidate that is no better is seldom adopted, and one that is better by
0.10 is kept out about half the time.

The [minimum detectable difference](#minimum-detectable-effect) depends on how
far the two sides agree: on average it is 0.161 for planning and 0.149 for
implementation when their medians correlate at 0.5, and 0.235 and 0.217 when
they are independent. The real one is known only once a candidate is rated.

The held-out projects are one project of 39 items. Their condition catches a
gross failure only, and is no evidence that a prompt carries over to other
projects.

### The candidates

Named before any rating, in `holdout-candidates.json`. Nothing else is scored
on the held-out set:

| Name | Role | What it is |
|---|---|---|
| `baseline` | `baseline` | today's `estimate.mjs` |
| `judgment-prompt` | `decide` | a new prompt for each target, [tuned on dev](#judgment-prompts) |
| `formula-local` | `decide` | a formula fitted on dev, over the answers of a local model |
| `formula-claude` | `reference` | the same kind of formula, over the answers of a Claude model |

## The held-out set and its ledger

The held-out set is the held-out items of the tuning projects and every item of
the held-out projects. It can judge a candidate only while no candidate was
chosen by it, so each has one run for each target.

```sh
cargo run -q --release -p rdm-devtools --bin rdm-measure -- estimate-eval score \
  --corpus ~/rdm-bench/estimator/corpus.jsonl \
  --corpus ~/rdm-bench/estimator/corpus-other-projects.jsonl \
  --projects ~/rdm-bench/estimator/study/projects.json \
  --ratings heldout-ratings.jsonl --baseline baseline-heldout-ratings.jsonl \
  --holdout --candidate judgment-prompt --format markdown
```

`holdout-candidates.json` in `--registry` names the candidates in advance, each
with a role:

| Role | What its run does |
|---|---|
| `baseline` | Scores the estimator in use, alone. Nothing is decided. |
| `decide` | Is compared with the baseline in place, and adopted or not. |
| `reference` | Is compared likewise, and never adopted. |

The **baseline in place** for a target is the last one in the ledger with the
role `baseline` or the decision `adopt`. The stored held-out ratings of an
adopted candidate are therefore the next baseline, without another run. When a
candidate was adopted for one target only, the targets have different
baselines, and a later candidate is scored in two commands, one for each
`--target`, from the same ratings.

Besides what `score` [always refuses](#scoring-a-candidate), `--holdout`
refuses, for all targets before anything is computed:

- `--tails`, and a candidate that is not named in `holdout-candidates.json`;
- a rating of a dev item;
- ratings of fewer than 3 repeats, or in which an eligible item has a repeat
  that is missing or ungraded, on either side;
- a `decide` or `reference` candidate that has an entry for the target, or a
  `--baseline` that is not the one in place;
- a `baseline` run with `--baseline`, of another module than the checkout's
  `estimate.mjs`, or of an estimator and rater that have an entry for the
  target.

A run appends one line for each target to `holdout-ledger.jsonl` in the
registry, and only then prints its result. If the line cannot be written, there
is no result. The ledger is committed, so a line has aggregates only: the date,
the candidate and its role, the target, the models and repeats, the figures of
each stratum of the tuning projects, of those combined and of the held-out
projects combined, the strata without an AUC, the untested conditions and the
decision. It also has the seconds of one rating on average (`secondsPerItem`),
and for a local scorer whose memory was measured at every rating the highest
peak (`peakMemoryBytes`). Older lines lack both. `definitionSha256` is the hash
of the estimator module's hash and the rater command. The command itself is
left out, because it can hold a local path. For a
[formula](guides/judge-a-formula.md) it is the hash of the coefficients file's
hash and the scorer's definition: its model, weights, wording, settings and
limit.

`judgment-prompt` and `formula-local` were judged on 2026-12-25, for both
targets, and [neither](#the-decision) [was adopted](#formulas). So the baseline in place is still today's
`estimate.mjs` for both, and `baseline-heldout-ratings.jsonl` is the `--baseline`
of the next candidate.

To look at a result again, copy the registry without its ledger, or with the
lines before that run, and pass the copy as `--registry`. The same ratings give
the same figures.

**An item that never gets a rating.** A held-out run needs every repeat of
every eligible item, and `rate` makes an ungraded call again each time it is
run. When a held-out item still has an ungraded repeat after five runs of
`rate` that no usage limit or outage stopped, stop there and do not score.
Report the item and its `error` to whoever decides about the study. The item
is not left out, fewer repeats are not accepted, and neither the prompt nor the
rater is changed for it: by then the other ratings exist, and a rule that is
relaxed after them could be chosen for its result. A change to this rule holds
for every candidate, and is written here before the next one is rated.

**When an entry may be replaced.** Entries are never edited or deleted, with
one exception. When a commit changes what `score` computes after the baseline
was scored, its entries are deleted, the baseline is scored again from the same
ratings, and the figures in this document are corrected. This is allowed for
the first baseline alone, and only until the first candidate is scored: it has
no decision, and nothing has been compared with it yet.

## Stated gaps

- **Collapsed dispatches are excluded, not measured.** When the exclusion was
  added, it held 130 finished items (76 tasks and 48 phases of the corpus
  before it, plus 6 that had fallen in the exclusion window); it now holds
  143. They went from `not-started` / `open` straight to
  `reviewed` or `done` in one commit, so their in-flight transitions are
  unobservable. Most of the tasks finished by then are in this bucket, and it
  leans to the `tier` era (97 of the 124 removed corpus items). None of the
  removed items had a non-zero burden from their reviews or runs either, so the
  exclusion does not remove known rework.
- **Verify failures are unrecorded** in plan data, so they are not in the
  burden.
- **Tokens** exist only for units whose session was archived. The first
  transcripts are from 2026-11, and run records from late 2026-09.
- **An approval is recorded after the fact.** An orchestrator may launch the
  implementer moments before it submits the approving review. The plan was then
  not approved when the implementation began, so the record has no plan and its
  planning is unobserved.
- **The text may be older than the approval.** An edit of a plan that was
  committed only together with its approval, or after it, is not in the text
  recorded.
- **A sidecar archived mid-run stays stale.** It is rewritten when its Workflow
  run ends, not appended to, so the archive keeps the first copy. The agents
  that ran later are still counted from their own transcripts, but the run's
  recorded result and labels are missing.
- **Renamed or renumbered phases** lose their history before the rename and
  land in `no-pre-dispatch-revision`.
- **Infrastructure parks.** A harness or API failure could be recorded as
  `blocked`. Such parks inflate the burden and cannot be told from real ones.
  The bug behind them is still open, so no window can be drawn.
- **The search for held-out items in a prompt finds names only**, and not
  those that are ordinary words. See [A prompt that names a held-out
  item](#a-prompt-that-names-a-held-out-item).
- **A planning stage that was parked or escalated counts as clean** when it had
  no change request and no superseded plan. There are 20 such items in the
  tuning projects, 10 in each. `score` prints their number.
- **Superseded plans are not dated.** One replaced after the implementation
  began counts as planning rework all the same: the plan did not hold.
- **An observed implementation without a recorded plan is left out.** There are
  5 in the tuning projects.
- **Only a large improvement can be shown.** See [What the rule can
  show](#what-the-rule-can-show).
- **The interval of a small group is too narrow.** The interval of the
  difference in a single stratum, or in the held-out projects, excludes 0 in
  5.2 to 10.5% of the simulated cases without a difference, instead of 5%,
  because few roadmaps are resampled. In the [rule](#the-decision-rule) this
  can only keep a candidate out, by its second and third condition.
- **Another rating of the baseline passes for the one in the ledger.**
  `--holdout` compares the `definitionSha256` of the `--baseline` ratings with
  the ledger, and that covers the estimator module and the rater command only. A
  second rating by the same command has the same hash, even when `--model opus`
  means another model by then, so nothing detects that `--baseline` holds other
  ratings than those scored. Another AUC shows it afterwards: the candidate's
  entry records the `baselineAuc` it was compared with, and the entry of the
  baseline in place has the `auc` that was scored.
- **The study's rater knows less than a real one.** It runs with `--safe-mode`,
  so that a candidate rated weeks later meets the same conditions as the
  baseline. The rater of a real dispatch also has the context Claude Code
  loads, such as the project's `CLAUDE.md`.

- **Each judgment prompt was chosen among three versions on one half of dev**,
  so its figures there are flattered. On the other half the combined differences
  are no smaller, but [those on rdm are below
  0](#the-chosen-versions-on-dev). Both halves are two projects of one operator.
- **What a body or a plan claims is taken as stated.** The rater cannot look
  whether the coupling it names is all there is.
- **The implementation prompt may have learned project A's work.** What it
  gained on dev came mostly from A. On the [held-out
  items](#on-the-held-out-items) the difference is 0.0886 for A, but -0.0456 for
  `rdm/effort` and -0.0543 for B. The planning prompt shows no such pattern: its
  small gain there is about the same for all three (0.0284, 0.0315 and 0.0313).
- **Size was not validated.** The [effort and size](#effort-and-size) figures
  only describe it, and none for size is recorded here.
- **The frozen candidate module has no automated test.** The study's runs
  exercised both builders of `judgment-prompt.mjs`, the implementation one with
  an object only. Its branch for a string was compared by hand only: the same
  plan and reviews gave the same prompt in both forms. The module is not
  shipped. It must not be edited, because the
  [ledger](#the-held-out-set-and-its-ledger) names its hash.

## Scoring a candidate

A *candidate* is a module that imports nothing and exports the functions below,
or a formula over the scores of a model, for which [Judging a
formula](guides/judge-a-formula.md) has the steps.
`judgment-prompt.mjs` is [one](#judgment-prompts). `--estimator-lib` takes its
absolute path.

- `buildEstimatorPrompt(body)`: the prompt for an item's body.
- `buildImplementationEstimatorPrompt({ plan, reviews })`, optional: the prompt
  of the implementation target. `plan` is the text of the approved plan, and
  `reviews` the [rounds](#when-implementation-began) of its reviews, oldest
  first, each `{ verdict, summary, comments }`. Without it, as today, both
  targets get the prompt for the body.

```sh
# 1. Prompts (no spend). Without --estimator-lib: the current estimate.mjs.
cargo run -q -p rdm-devtools --bin rdm-measure -- estimate-eval prompts \
  --corpus ~/rdm-bench/estimator/corpus.jsonl \
  --corpus ~/rdm-bench/estimator/corpus-other-projects.jsonl \
  --projects ~/rdm-bench/estimator/study/projects.json --split dev \
  --estimator-lib /path/to/candidate-estimate.mjs --out prompts.jsonl

# 2. Rate (COST: --repeats rater calls per prompt, 3 by default). First with
#    --dry-run, which calls nobody. The prompt arrives on stdin; the rater runs
#    in an empty temporary directory with RDM_ROOT/RDM_PROJECT removed. Disable
#    tools so it cannot look anything up, and use --safe-mode so that this
#    machine's instructions, hooks and plugins stay out.
cargo run -q -p rdm-devtools --bin rdm-measure -- estimate-eval rate \
  --prompts prompts.jsonl --out ratings.jsonl \
  --rater-cmd 'claude -p --model opus --effort low --output-format json --tools "" --safe-mode --no-session-persistence'

# 3. Score on dev (pure, free, repeatable), and compare with the ratings of the
#    estimator in place.
cargo run -q --release -p rdm-devtools --bin rdm-measure -- estimate-eval score \
  --corpus ~/rdm-bench/estimator/corpus.jsonl \
  --corpus ~/rdm-bench/estimator/corpus-other-projects.jsonl \
  --projects ~/rdm-bench/estimator/study/projects.json \
  --ratings ratings.jsonl --baseline baseline-ratings.jsonl \
  --tails ~/rdm-bench/estimator/study/tails.json --format markdown
```

`--corpus` has no default, so that nobody scores the
[synthetic corpus](#the-synthetic-fixtures) by mistake.

`prompts` builds the prompts of one split, and `--split` has no default either:
`dev` is the dev items of the tuning projects, and `heldout` their held-out
items with every item of the held-out projects. Nothing else is rated. Each
line has the `targets` its rating is for. A prompt that is the same for both
targets is one line, so it is rated once. `--target` builds the prompts of one
target only.

It refuses to run when `heldout-projects.json` in `--registry` (default
`tests/fixtures/estimate-history`) is missing or is not what the
[rule](#project-groups) gives for these corpora. Stderr has a JSON summary of
counts: the prompts and what they were built from for each target, the items
left out by reason, and the search for [names of held-out
items](#a-prompt-that-names-a-held-out-item).

`rate` rates each prompt `--repeats` times, one line of `--out` per call. It
reads the `difficulty` from a `claude -p --output-format json` envelope (the
last `StructuredOutput` input, else the `result` text) or from bare JSON. A
failed call or an answer outside the four ratings is recorded as
`difficulty: null` and counted as ungraded, never coerced. The answer may also
have a `size`, a whole number from 1 to 5; another value is left out with the
reason in `sizeError`, and the difficulty still counts. The models, tokens and
cost are those the envelope names.

`score` gives, for each target, the [statistics](#statistics) of each stratum
and of all combined, and those of `--baseline` with the difference. `--target`
limits it to one target; the default is every one the ratings are for. It also
gives the [effort and size](#effort-and-size) figures, the models that answered
each side, with a warning when they differ, and for planning the number of
items that were parked or escalated without rework, which count as clean. The
output has labels, eras, model names and numbers only, so all of it may be
copied into this document.

`--tails` writes the misrated items of each target to a JSON file: `underrated`
(median `easy` or below, with rework, the highest burden first) and `overrated`
(median `hard`, without rework). They show where a prompt goes wrong. The file
names items, so it stays outside the repo.

It refuses, with nothing printed:

- a rating of an item that the corpora do not have;
- a rating of an item of a project left out of the study, and without
  `--holdout` one of the held-out set, which is for judging a finished
  candidate [once](#the-held-out-set-and-its-ledger);
- a file with ratings of two estimator modules, two raters, or two prompts for
  one item and target;
- a target that the ratings or the baseline have no rating for.

### Resuming a rating run

Each finished call is appended to `--out` at once, so a run that is killed
loses only the calls in flight. The same command resumes it: a call (item,
prompt and repeat) that `--out` has a rating for is not made again, and one
that ended ungraded is. A finished run makes no call when repeated, and
`--repeats 5` after 3 makes only the two missing passes.

- The first repeat of every item comes before the second of any, so a run cut
  short holds whole passes.
- `--max-calls N` makes at most N calls now, and exits 0.
- After `--max-consecutive-failures` failed calls in a row (default 8) no new
  call starts, and the command exits 3. A usage limit fails every call.
- `--dry-run` calls nobody. It prints the calls planned, done and pending, and
  projects tokens, cost and time from the rated calls in `--out`.
- An `--out` made with another estimator module or another rater command is
  refused.
- A last line that a crash cut short is dropped, and its call made again. Any
  other line that is not a rating is an error.

At the end the file is put in the order of the prompts and their repeats, and
the failed calls that were made again are dropped from it.

### A prompt that names a held-out item

An example taken from a held-out item would let a prompt remember the answer.
So `prompts` refuses, for either split and before anything is spent, a module
whose own text names one. It builds the module's prompts with an empty body,
plan and list of reviews, and searches them, ignoring case, for each held-out
item's:

- stem, and the stem without its `phase-N-`, as a whole word;
- title.

A stem that has no hyphen without its `phase-N-`, and a title of one word, are
ordinary words, so they are not searched for. `leakSearch` in the summary says
how many there were of each. An example that names no item, or tells of one in
other words, is not found either: take examples from the dev split only.

## Where the real data is

Real corpora, indexes, ratings and exclusions are kept in
`~/rdm-bench/estimator/` on the maintainer's machine:

| File | What it is |
|---|---|
| `corpus.jsonl` | rdm's corpus |
| `dispatch-index.jsonl` | rdm's dispatch index |
| `exclusions.json` | rdm's exclusion window and excluded items |
| `baseline-ratings-for-corpus.jsonl` | the ratings behind [the first baseline](#the-first-baseline), one per item, in the format before the repeats |
| `score.json` | their score by the old report; held-out tails, not for anchors |
| `corpus-other-projects.jsonl`, `dispatch-index-other-projects.jsonl` | the corpus and the index of four other projects |
| `mine-rdm.log`, `mine-other-projects.log` | the counts each mine printed |
| `baseline-374-items/` | the first corpus, with its ratings, exclusions and score; held-out tails, not for anchors |
| `archive-clone/` | the copy of the transcript archive the indexes were made from |
| `study/projects.json` | the label of each project |
| `study/env.sh` | the commands of the rating runs |
| `study/baseline-dev-*` | the prompts, ratings, log and score behind the dev part of [Baseline](#baseline) |
| `study/baseline-dev-tails.json` | the misrated dev items for each target: where examples for a prompt come from. Those of the levels `trivial` and `easy` also come from [other dev items](#where-the-anchors-come-from) |
| `study/baseline-heldout-*` | the same for the held-out set, without tails; not for anchors. The ratings are the `--baseline` of the next candidate |
| `study/halves.json` | which half of dev each item is in, for the [judgment prompts](#judgment-prompts) |
| `study/names.json` | the names that those prompts were searched for |
| `study/planning-v*`, `study/implementation-v*` | the versions of those prompts, with their built prompts, ratings, logs and tails |
| `study/formula/` | the [formulas](guides/judge-a-formula.md): scores, coefficients, reports and ratings; those with `heldout` in the name are not for anchors |
| `study/judgment-heldout-*` | the held-out run of the candidate `judgment-prompt`: prompts, ratings, log and score; not for anchors |

- It is outside git, and must stay there: the files quote private plan repos.
- Nothing backs it up. The corpora and the indexes can be made again from the
  plan repo and `~/rdm-transcript-archive`, but the ratings would cost new
  rater calls.
- `~/rdm-transcript-archive` is not backed up either, and it is the only copy
  of the sessions Claude Code has since deleted.

## The synthetic fixtures

`tests/fixtures/estimate-history/` holds a small invented history of a project
that does not exist: 14 corpus items over the three eras, and one item for each
common reason to leave one out. It lets the tests run the real miner.

`dispatch-index.jsonl` and `exclusions.json` are written by hand, and the tests
build the plan repo itself. `corpus.jsonl` is what the miner makes of it, with
each commit id replaced by a label. After a change to any of these, or to what
the miner writes, make it again and read the diff:

```sh
cargo test -p rdm-devtools --test measure_estimate_history \
  regenerate_the_synthetic_corpus -- --ignored
```

The [groups](#project-groups), the [candidates](#the-candidates) and the
[ledger](#the-held-out-set-and-its-ledger) lie beside them and are not
invented: `heldout-projects.json`, `holdout-candidates.json` and
`holdout-ledger.jsonl` hold the counts and results of the real corpora.
`judgment-prompt.mjs` is no fixture either: it is the
[candidate](#judgment-prompts) of that name, frozen as it was judged.
`formula-local.json` and `formula-claude.json` are the two frozen
[formulas](decisions/the-formulas-scorer.md).

## Baseline

Today's `estimate.mjs`, rated on 2026-12-25 with the command under [Scoring a
candidate](#scoring-a-candidate), three times for each item. Its model and
effort are what `rdm model resolve estimate` gives for Claude, and
`claude-opus-5-6` answered every call. The prompt has the item's body for both
targets, so one rating serves both. No call failed and no answer was ungraded:

| Split | Items | Calls | Input tokens | Output tokens |
|---|---|---|---|---|
| dev | 442 | 1,326 | 4.92M | 0.22M |
| held out | 186 | 558 | 2.08M | 0.09M |

It took about ten minutes at 8 calls in parallel. The input tokens include the
cached ones.

### On dev

Planning:

| Stratum | Items | Rework | AUC | Rho | Equal pairs | All equal | Levels apart |
|---|---|---|---|---|---|---|---|
| A/effort | 258 | 52 | 0.5977 [0.5196, 0.6698] | 0.1598 [0.0383, 0.2697] | 0.9638 | 0.9457 | 0.0362 |
| rdm/effort | 157 | 13 | 0.6012 [0.4133, 0.7266] | 0.1083 [-0.0794, 0.2450] | 0.9660 | 0.9490 | 0.0340 |
| rdm/tier | 27 | 6 | 0.3294 [0.2115, 0.7222] | -0.2599 [-0.4296, 0.2928] | 0.9753 | 0.9630 | 0.0247 |
| combined | 442 | 71 | 0.5956 [0.5247, 0.6582] | - | 0.9653 | 0.9480 | 0.0347 |

The [minimum detectable difference](#minimum-detectable-effect) is 0.0962. 16
of the items without rework were parked or escalated in planning.

Implementation:

| Stratum | Items | Rework | AUC | Rho | Equal pairs | All equal | Levels apart |
|---|---|---|---|---|---|---|---|
| A/effort | 257 | 65 | 0.6211 [0.5441, 0.6932] | 0.1949 [0.0624, 0.3198] | 0.9637 | 0.9455 | 0.0363 |
| rdm/effort | 156 | 27 | 0.6269 [0.4986, 0.7287] | 0.1728 [-0.0096, 0.3269] | 0.9658 | 0.9487 | 0.0342 |
| rdm/tier | 27 | 12 | 0.6667 [0.4011, 0.8571] | 0.2081 [-0.2307, 0.6236] | 0.9753 | 0.9630 | 0.0247 |
| combined | 440 | 104 | 0.6229 [0.5574, 0.6832] | - | 0.9652 | 0.9477 | 0.0348 |

The minimum detectable difference is 0.0902.

By the [effort](#effort-and-size) the item's agent was given:

| Target | Effort | Items | Rework | AUC |
|---|---|---|---|---|
| planning | medium | 144 | 16 | 0.5209 [0.3916, 0.6478] |
| planning | high | 114 | 19 | 0.5539 [0.5217, 0.5922] |
| planning | unknown | 184 | 36 | 0.5815 [0.4763, 0.6695] |
| implementation | low | 15 | 1 | 1.0000 [n/a] |
| implementation | medium | 128 | 16 | 0.5635 [0.4633, 0.6761] |
| implementation | high | 114 | 35 | 0.5170 [0.4636, 0.5659] |
| implementation | unknown | 183 | 52 | 0.5580 [0.4693, 0.6426] |

### On the held-out set

The run is in the [ledger](#the-held-out-set-and-its-ledger), and is what the
[first candidate](#judgment-prompts) was compared with. `B/effort` is the held-out project. It is not
part of the combined figures.

Planning:

| Stratum | Items | Rework | AUC | Rho | Equal pairs | All equal | Levels apart |
|---|---|---|---|---|---|---|---|
| A/effort | 82 | 13 | 0.6031 [0.4706, 0.7254] | 0.1563 [-0.0338, 0.3247] | 0.9675 | 0.9512 | 0.0325 |
| rdm/effort | 56 | 10 | 0.4967 [0.3296, 0.6593] | -0.0048 [-0.2443, 0.2252] | 0.9762 | 0.9643 | 0.0238 |
| rdm/tier | 9 | 3 | 0.6667 [n/a] | 0.2887 [n/a] | 1.0000 | 1.0000 | 0.0000 |
| combined | 147 | 26 | 0.5684 [0.4622, 0.6646] | - | 0.9728 | 0.9592 | 0.0272 |
| B/effort | 39 | 7 | 0.5089 [0.2606, 0.7278] | 0.0063 [-0.3410, 0.3067] | 1.0000 | 1.0000 | 0.0000 |

Implementation:

| Stratum | Items | Rework | AUC | Rho | Equal pairs | All equal | Levels apart |
|---|---|---|---|---|---|---|---|
| A/effort | 82 | 22 | 0.5504 [0.4296, 0.6632] | 0.0846 [-0.1345, 0.2892] | 0.9675 | 0.9512 | 0.0325 |
| rdm/effort | 56 | 8 | 0.5924 [0.3409, 0.7766] | 0.1292 [-0.1630, 0.3815] | 0.9762 | 0.9643 | 0.0238 |
| rdm/tier | 9 | 5 | 0.9500 [n/a] | 0.7432 [n/a] | 1.0000 | 1.0000 | 0.0000 |
| combined | 147 | 35 | 0.5644 [0.4602, 0.6599] | - | 0.9728 | 0.9592 | 0.0272 |
| B/effort | 39 | 14 | 0.6457 [0.5130, 0.7546] | 0.2789 [0.0915, 0.4353] | 1.0000 | 1.0000 | 0.0000 |

The minimum detectable difference is 0.1431 for planning and 0.1432 for
implementation, and 0.3270 and 0.1675 for the held-out project alone. 4 of the
planning items without rework were parked or escalated.

### Reading it

- **The rating says little about the outcome.** On dev the combined AUC is 0.60
  for planning and 0.62 for implementation. Both intervals lie above 0.5, so it
  is better than chance, but not by much.
- **On the held-out set it cannot be told from chance.** The combined AUC is
  0.57 for planning and 0.56 for implementation, and both intervals include
  0.5. They include the dev figures as well.
- **About half the items are rated `hard`.** The median is `hard` for 213 of
  the 442 dev items, `moderate` for 190, `easy` for 34 and `trivial` for 5. A
  wrong rating is mostly too high: 170 of the 371 items without rework in
  planning were rated `hard`, and 5 of the 71 with rework `easy` or below. For
  implementation it is 145 of 336 and 4 of 104.
- **The repeats agree.** 95% of the dev items got the same rating three times,
  and the difference between the repeats is 4% of the variance of a rating. The
  [simulation](#what-the-rule-can-show) assumed 20%. More repeats would change
  little.
- **Within an effort level the AUC is lower** than the combined one, but for a
  level with a single reworked item. The levels are small and many items have
  no recorded effort, so this shows no more than that the effort given may
  account for a part of the result.

### The first baseline

Before the targets were scored apart, the same prompt was rated once per item,
over the held-out split of the first corpus, and scored by the report `score`
gave then: rho of the rating with the burden of the whole item, planning and
implementation together, for each era of rdm. These figures are history. They
cannot be compared with those above. The rater was `claude -p --model opus
--effort low --output-format json --tools ""` (concurrency 4). The profile was
named directly, because `rdm model resolve` had no `estimate` step then. Every
answer parsed. Ratings were dropped when their item left the corpus.

The figures here are for the corpus mined on 2026-12-24. It has 505 items
(pre-tier 55, tier 233, effort 217; dev 361, held-out 144; 445 phases, 60
tasks). Excluded were 306 `wont-fix`, 143 `collapsed-dispatch`, 127
`no-pre-dispatch-revision`, 8 `exclusion-window` and 6 `excluded-item`. Of the
144 held-out items 110 are rated: 1 trivial, 19 easy, 53 moderate, 37 hard and
none ungraded. The other 34 were finished later.

The rho was -0.02 over 18 items of the `pre-tier` era, 0.11 over 69 of `tier`
and -0.04 over 23 of `effort`. The difficulty recorded at dispatch had 0.15
over 51 items of `tier` and -0.35 over the 23 of `effort`. The first corpus had
374 items and 111 ratings, and gave the same rho for the current prompt but for
-0.06 in `effort`.

What could be read from them:

- The burden is zero for 401 of 505 items, so the correlations rest on a small
  number of reworked items, and none had an interval. They are weak evidence.
- Within each era the prompt's rho with the burden was near zero. In the
  `effort` era the recorded difficulty ranked *inversely* with burden; the
  prompt did not repeat that.
- 30 of the 37 `hard` ratings fell on items with no burden. These items are
  held out, so none of them may serve as an example in a prompt.

### Coverage

rdm's corpus of 2026-12-24, with four other projects mined the same day:

| Project | Era | Items | Reworked or parked | Planning observed | Implementation observed | With tokens | Units | Units with tokens |
|---|---|---|---|---|---|---|---|---|
| rdm | pre-tier | 55 | 1 | 0 | 0 | 0 | 0 | 0 |
| rdm | tier | 233 | 52 | 36 | 37 | 0 | 0 | 0 |
| rdm | effort | 217 | 51 | 213 | 216 | 169 | 219 | 185 |
| A | effort | 342 | 131 | 340 | 339 | 171 | 386 | 188 |
| B | tier | 329 | 12 | 0 | 0 | 0 | 0 | 0 |
| B | effort | 40 | 17 | 39 | 39 | 39 | 46 | 46 |
| C | effort | 23 | 5 | 23 | 23 | 23 | 24 | 24 |
| D | effort | 11 | 3 | 11 | 11 | 7 | 12 | 7 |

The eras are the built-in ones, for the other projects too. Units are those of
the mined items. The index covers unfinished items as well:

| Project | Units | Indexed | `session-not-archived` | `unit-incomplete` | `no-spend-in-window` |
|---|---|---|---|---|---|
| rdm | 240 | 198 | 36 | 5 | 1 |
| A | 392 | 192 | 196 | 3 | 1 |
| B | 46 | 46 | 0 | 0 | 0 |
| C | 24 | 24 | 0 | 0 | 0 |
| D | 12 | 7 | 4 | 1 | 0 |

Of rdm's 505 items, the implementation start comes from the index for 165, from
a plan approval for 88 and from the dispatch for 251, and is unknown for 1. The
plan is recorded for 249; 251 items have none, and for 5 it was not approved by
then. No plan was `not-committed`. For 5 of the 249, the first revision
committed after the approval has another text than the one recorded.

### Reproducing the figures

rdm's plan repo is private, so only someone who has it can reproduce rdm's
figures. Anyone can run the same commands on a plan repo of their own.

```sh
slug() { printf '%s' "$1" | tr -c 'A-Za-z0-9' '-'; }

# 1. Archive the transcripts.
cargo run -q -p rdm-devtools --bin rdm-measure -- archive-transcripts \
  --to ~/rdm-transcript-archive --all-sessions \
  --exclude-project-slug "$(slug "$HOME/Projects/<a project to leave out>")"

# 2. Index what each dispatch unit cost.
cargo run -q -p rdm-devtools --bin rdm-measure -- index-dispatch \
  --archive ~/rdm-transcript-archive --project rdm \
  --out ~/rdm-bench/estimator/dispatch-index.jsonl

# 3. Mine the corpus.
cargo run -q -p rdm-devtools --bin rdm-measure -- mine-estimate-corpus \
  --project rdm --dispatch-index ~/rdm-bench/estimator/dispatch-index.jsonl \
  --with-tokens --exclusions ~/rdm-bench/estimator/exclusions.json \
  --out ~/rdm-bench/estimator/corpus.jsonl
```

A plan repo grows: mining it again gives the items finished since as well.

## Judgment prompts

The candidate `judgment-prompt` (`tests/fixtures/estimate-history/judgment-prompt.mjs`)
has two prompts. The planning prompt reads an item's body and asks how easily a
capable engineer would settle on a wrong or incomplete approach. The
implementation prompt reads the approved plan with its reviews and asks how
likely someone who follows the plan is to deliver a fault that a careful
reviewer would send back. It also returns a `size` from 1 to 5.

Both weigh the same four things, in this order:

1. **Ambiguity**: what the text leaves open.
2. **Subtlety**: whether a sensible solution can be wrong in a way that is easy
   to miss.
3. **Verification**: whether something would say so if the work were wrong.
4. **Coupling**: how many places have to change together or stay in agreement.

They say outright that size never raises the rating: not the length of the
text, nor the number of steps, files or lines. Every level has examples of
the kind of work, in general terms. The implementation prompt also reads the
reviews as evidence: several remarks of substance raise the level.

The rater has no tools and is told to judge from the text alone. It would
otherwise look at the code as it is today, which holds the finished work, and
its rating would no longer be blind.

### The two halves of dev

The dev items are split in two by a hash of the project's label and the
roadmap, or of the item for a task, so that a roadmap stays in one half. The
*working* half is what the prompts were written from: only its items were
read, and only its figures decided between versions. The *check* half was
rated once, with the chosen version, and nothing was changed after it.

| Half | Planning: items | Rework | Baseline AUC | Implementation: items | Rework | Baseline AUC |
|---|---|---|---|---|---|---|
| working | 268 | 39 | 0.6079 | 267 | 66 | 0.6460 |
| check | 174 | 32 | 0.5637 | 173 | 38 | 0.5846 |

While the study ran, a crash of the harness, since repaired, printed about 450
characters of one check-half plan, without its outcome, and the end of a log
showed the ids of two check-half items with their baseline ratings. No prompt
drew on either.

### Where the anchors come from

| Level | Source |
|---|---|
| `trivial`, `easy` | working-half items that the baseline rated `trivial` or `easy` and that had no rework |
| `moderate`, `hard` | the working half's [tails](#scoring-a-candidate): items with rework that were rated too low, and items without rework that were rated `hard` |

The low levels do not come from the tails alone, because the tails cannot
describe them: an item that was rated `easy` and was easy is in neither. Later
versions were written from how the version before had rated the working half. No
example describes an item that could be recognized, and none comes from the
check half or the held-out set.

### The search for names

The prompts are public and were written from private plans. So each version was
searched, before its first rating, for whole words and phrases from one fixed
list, ignoring case: 5 project names, 27 crate names, 1,250 item ids, 2,305
stems, 215 roadmap slugs, 1,250 item titles and 3,489 file names of this
repository, 8,517 different names in all. The titles of roadmaps were not in
the list, since the corpora do not have them. The rule was fixed before the
first search:

- **Accepted** is a name that is one word of letters and an ordinary one: a
  lower-case entry of `/usr/share/dict/words`, as it stands or without an
  ending `s`, `es`, `d`, `ed` or `ing` (`ies` counts as `y`). Also `json`, which the answer's format
  needs.
- **Never accepted** is a project or crate name, any other word, and any name
  with a space, hyphen, underscore, dot, slash or digit.

The frozen module has no hit that the rule refuses, and 32 that it accepts. One
is the name of an item only. The others are also names of files here:
`access`, `agents`, `change`, `changed`, `child`, `command`, `commands`,
`counts`, `documents`, `json`, `kind`, `late`, `limit`, `lines`, `list`,
`main`, `next`, `phase`, `place`, `plan`, `processes`, `rate`, `reviews`,
`run`, `runs`, `search`, `settings`, `settled`, `state`, `tests`, `view`.

The item's criterion had asked for no hit at all, which no prompt about plans
and reviews can meet. On 2026-12-25 the operator amended it to this rule.

### The versions

Each version was rated on the working half, three times for each item, by the
rater of the [baseline](#baseline). `claude-opus-5-6` answered every call, no
answer was ungraded, and no `size` was missing. Differences are to the baseline
on the same items. A project's figure is its strata combined.

Planning, 268 items, 39 with rework:

| Version | AUC | Difference | rdm: AUC | Difference | A: AUC | Difference | trivial / easy / moderate / hard |
|---|---|---|---|---|---|---|---|
| **1** | 0.6331 [0.5527, 0.7087] | 0.0252 [-0.0746, 0.1245] | 0.7139 | 0.0928 | 0.6134 | 0.0087 | 2 / 38 / 171 / 57 |
| 2 | 0.6339 [0.5477, 0.7153] | 0.0259 [-0.0392, 0.0971] | 0.6888 | 0.0676 | 0.6205 | 0.0157 | 2 / 35 / 121 / 110 |
| 3 | 0.6584 [0.5663, 0.7473] | 0.0505 [-0.0411, 0.1490] | 0.5792 | -0.0419 | 0.6778 | 0.0731 | 3 / 41 / 131 / 93 |

Implementation, 267 items, 66 with rework:

| Version | AUC | Difference | rdm: AUC | Difference | A: AUC | Difference | trivial / easy / moderate / hard |
|---|---|---|---|---|---|---|---|
| 1 | 0.6134 [0.5354, 0.6858] | -0.0326 [-0.1114, 0.0472] | 0.5891 | -0.0445 | 0.6214 | -0.0287 | 4 / 49 / 177 / 37 |
| **2** | 0.7190 [0.6425, 0.7853] | 0.0730 [-0.0161, 0.1601] | 0.6588 | 0.0252 | 0.7387 | 0.0886 | 4 / 66 / 116 / 81 |
| 3 | 0.7530 [0.6877, 0.8102] | 0.1070 [0.0184, 0.1982] | 0.5909 | -0.0427 | 0.8060 | 0.1559 | 3 / 62 / 103 / 99 |

- **Version 1** put about two thirds of the items in `moderate`, and most of
  the rework with them.
- **Version 2** says more plainly than version 1 that `moderate` is no safe
  middle, and names the work that is `easy` instead. For planning it raises
  work that changes what others rely on, however well the new behaviour is
  described. For implementation it raises what the tests do not run, such as
  builds, installation, instructions and the tests themselves, and it asks for
  two or more remarks of substance before the reviews count.
- **Version 3** for planning treats a decision that the text names itself as
  half made. For implementation it rates work `hard` whose faults show only on
  another machine, in a later run or to another user.

The rule for the choice was fixed before the first version: among the versions
whose difference is negative on neither tuning project, the highest combined
difference, and within 0.01 the earlier version. That is version 1 for planning
and version 2 for implementation. Version 3 has the highest combined difference
for both targets and loses on rdm in both, so what it gained came from project A
alone. Differences below about 0.05 between versions are noise.

### The chosen versions on dev

| Target | Half | Items | Rework | AUC | Difference | rdm: difference | A: difference |
|---|---|---|---|---|---|---|---|
| planning | working | 268 | 39 | 0.6331 [0.5527, 0.7087] | 0.0252 [-0.0746, 0.1245] | 0.0928 | 0.0087 |
| planning | check | 174 | 32 | 0.6165 [0.5151, 0.7120] | 0.0528 [-0.0390, 0.1527] | -0.0790 | 0.0720 |
| planning | all | 442 | 71 | 0.6296 [0.5634, 0.6924] | 0.0340 [-0.0327, 0.1018] | 0.0183 | 0.0370 |
| implementation | working | 267 | 66 | 0.7190 [0.6425, 0.7853] | 0.0730 [-0.0161, 0.1601] | 0.0252 | 0.0886 |
| implementation | check | 173 | 38 | 0.7227 [0.6083, 0.8233] | 0.1381 [0.0442, 0.2378] | -0.0105 | 0.1774 |
| implementation | all | 440 | 104 | 0.7222 [0.6592, 0.7792] | 0.0994 [0.0373, 0.1644] | 0.0160 | 0.1238 |

The working half's figures are flattered by the choice, the check half's are
not. The combined difference is no smaller on the check half, so the combined
figures show no sign that the prompts were fitted to the items they were
written from. On rdm alone the difference is smaller: there both chosen
versions are above the baseline on the working half and below it on the check
half, which has 5 items with rework for planning and 10 for implementation.

By stratum, on all of dev:

| Target | Stratum | Items | Rework | AUC | Difference |
|---|---|---|---|---|---|
| planning | A/effort | 258 | 52 | 0.6347 [0.5647, 0.7039] | 0.0370 [-0.0375, 0.1140] |
| planning | rdm/effort | 157 | 13 | 0.6071 [0.3896, 0.7654] | 0.0059 [-0.1499, 0.1517] |
| planning | rdm/tier | 27 | 6 | 0.5317 [0.2813, 0.8636] | 0.2024 [-0.0556, 0.3333] |
| implementation | A/effort | 257 | 65 | 0.7450 [0.6704, 0.8101] | 0.1238 [0.0529, 0.1968] |
| implementation | rdm/effort | 156 | 27 | 0.6509 [0.5253, 0.7619] | 0.0240 [-0.1092, 0.1664] |
| implementation | rdm/tier | 27 | 12 | 0.5278 [0.3125, 0.6250] | -0.1389 [-0.5313, 0.1875] |

The items without rework among all of a level, on all of dev:

| Target | trivial | easy | moderate | hard |
|---|---|---|---|---|
| planning | 6 of 6 | 63 of 68 | 236 of 278 | 66 of 90 |
| implementation | 8 of 8 | 105 of 116 | 159 of 197 | 64 of 119 |

- **Planning is not shown to be better than the baseline on dev.** Its interval
  includes 0.
- **Implementation is better on dev**, by 0.10, mostly in project A. On rdm the
  difference cannot be told from 0. The implementation prompt also has more to
  read than the baseline, which had the body alone, so this does not show how
  much the wording did and how much the plan and its reviews.

### On the held-out items

Rated and scored once, on 2026-12-25, with the module as committed. All 1,116
calls were answered by `claude-opus-5-6` and graded.

Planning:

| Stratum | Items | Rework | AUC | Baseline AUC | Difference |
|---|---|---|---|---|---|
| A/effort | 82 | 13 | 0.6315 [0.5063, 0.7775] | 0.6031 [0.4706, 0.7254] | 0.0284 [-0.0898, 0.1583] |
| rdm/effort | 56 | 10 | 0.5283 [0.3546, 0.6944] | 0.4967 [0.3296, 0.6593] | 0.0315 [-0.1021, 0.1475] |
| rdm/tier | 9 | 3 | 0.6944 [n/a] | 0.6667 [n/a] | 0.0278 [n/a] |
| combined | 147 | 26 | 0.5978 [0.4958, 0.6982] | 0.5684 [0.4622, 0.6646] | 0.0295 [-0.0562, 0.1179] |
| B/effort | 39 | 7 | 0.5402 [0.3125, 0.7037] | 0.5089 [0.2606, 0.7278] | 0.0313 [-0.1314, 0.1526] |

Implementation:

| Stratum | Items | Rework | AUC | Baseline AUC | Difference |
|---|---|---|---|---|---|
| A/effort | 82 | 22 | 0.6390 [0.5173, 0.7524] | 0.5504 [0.4296, 0.6632] | 0.0886 [-0.0089, 0.1848] |
| rdm/effort | 56 | 8 | 0.5469 [0.3557, 0.7639] | 0.5924 [0.3409, 0.7766] | -0.0456 [-0.2804, 0.2691] |
| rdm/tier | 9 | 5 | 0.6500 [n/a] | 0.9500 [n/a] | -0.3000 [n/a] |
| combined | 147 | 35 | 0.6186 [0.5172, 0.7177] | 0.5644 [0.4602, 0.6599] | 0.0542 [-0.0435, 0.1521] |
| B/effort | 39 | 14 | 0.5914 [0.4455, 0.7345] | 0.6457 [0.5130, 0.7546] | -0.0543 [-0.1947, 0.0833] |

`B/effort` is the held-out project and not part of the combined figures.
`rdm/tier` has too few items of one kind for an interval. The item's criterion
had asked for one in each stratum. On 2026-12-25 the operator amended it: such
a stratum is reported with its score and no interval.

### The decision

**Keep today's prompt, for both targets.** By the three conditions of the
[rule](#the-decision-rule):

| Condition | Planning | Implementation |
|---|---|---|
| `combined-better` | **failed**: 0.0295 [-0.0562, 0.1179] | **failed**: 0.0542 [-0.0435, 0.1521] |
| `no-stratum-worse` | met; `rdm/tier` untested | met; `rdm/tier` untested |
| `heldout-projects-not-worse` | met: 0.0313 [-0.1314, 0.1526] | met: -0.0543 [-0.1947, 0.0833] |

The minimum detectable difference is 0.1251 for planning and 0.1391 for
implementation. So this does not show that the prompts are no better, only that
the held-out items did not show them to be better.

What the figures suggest:

- **Planning gained little**, and here about the same everywhere. The combined
  difference was 0.03 on dev and is 0.03 here, as it is in each stratum and in
  the held-out project. If that is the true size, this study would most likely
  not have shown it. An item's body may simply say little about how its
  planning will go.
- **Implementation kept half of its gain**: 0.10 on dev and 0.05 here. What is
  left comes from project A again (0.09). On rdm and on the held-out project
  the difference is below 0, though neither can be told from 0. The prompt was
  tuned on two projects, and the larger one gave most of the reworked items, so
  it may have learned some of what goes wrong there and not in general.
- **Neither prompt ranks well by itself.** The combined AUC here is 0.60 and
  0.62. The interval for planning includes 0.5; the one for implementation lies
  just above it.

### What it cost

| Target | Runs | Calls | Input tokens | Output tokens | Cost |
|---|---|---|---|---|---|
| planning | three versions, check half | 2,934 | 14.8M | 0.51M | $43.44 |
| planning | held out | 558 | 2.8M | 0.09M | $8.00 |
| implementation | three versions, check half | 2,922 | 47.6M | 0.37M | $132.51 |
| implementation | held out | 558 | 9.8M | 0.07M | $27.41 |
| all | | 6,972 | 75.0M | 1.05M | $211.35 |

The input tokens include the cached ones. The cost is what the rater reports
for each call.

## Formulas

A formula rates from five scores that a model gives a text. `formula-local` has
the scores of `kev-9b-16k`, a model on the user's machine. `formula-claude` has
those of `claude-opus-5-6` and is a reference: it shows what the small model
costs in accuracy, and gets no decision. [The formula's
scorer](decisions/the-formulas-scorer.md) has the figures on dev and says how
both were made. Each was scored once on the held-out items, on 2026-12-25, the
reference first. No item was without a score.

Planning:

| Stratum | Items | Rework | Baseline AUC | `formula-local` | Difference | `formula-claude` | Difference |
|---|---|---|---|---|---|---|---|
| A/effort | 82 | 13 | 0.6031 | 0.4019 | -0.2012 [-0.3947, 0.0101] | 0.6048 | 0.0017 [-0.1083, 0.1164] |
| rdm/effort | 56 | 10 | 0.4967 | 0.5315 | 0.0348 [-0.1795, 0.2469] | 0.5707 | 0.0739 [-0.0398, 0.1778] |
| rdm/tier | 9 | 3 | 0.6667 | 0.4167 | -0.2500 [n/a] | 0.6944 | 0.0278 [n/a] |
| combined | 147 | 26 | 0.5684 | 0.4455 | -0.1229 [-0.2687, 0.0406] | 0.5945 | 0.0262 [-0.0555, 0.1078] |
| B/effort | 39 | 7 | 0.5089 | 0.6161 | 0.1071 [-0.2750, 0.4560] | 0.4487 | -0.0603 [-0.2136, 0.0714] |

Implementation:

| Stratum | Items | Rework | Baseline AUC | `formula-local` | Difference | `formula-claude` | Difference |
|---|---|---|---|---|---|---|---|
| A/effort | 82 | 22 | 0.5504 | 0.5530 | 0.0027 [-0.1284, 0.1276] | 0.5496 | -0.0008 [-0.0982, 0.0979] |
| rdm/effort | 56 | 8 | 0.5924 | 0.6810 | 0.0885 [-0.1265, 0.3482] | 0.5885 | -0.0039 [-0.1615, 0.2053] |
| rdm/tier | 9 | 5 | 0.9500 | 0.3250 | -0.6250 [n/a] | 0.5500 | -0.4000 [n/a] |
| combined | 147 | 35 | 0.5644 | 0.5789 | 0.0145 [-0.0995, 0.1207] | 0.5583 | -0.0061 [-0.0905, 0.0786] |
| B/effort | 39 | 14 | 0.6457 | 0.5229 | -0.1229 [-0.2778, 0.0184] | 0.5357 | -0.1100 [-0.2735, 0.0504] |

As before, `B/effort` is the held-out project, and `rdm/tier` has too few items
for an interval.

### The decision on the formula

**Keep today's prompt, for both targets.** By the three conditions of the
[rule](#the-decision-rule), for `formula-local`:

| Condition | Planning | Implementation |
|---|---|---|
| `combined-better` | **failed**: -0.1229 [-0.2687, 0.0406] | **failed**: 0.0145 [-0.0995, 0.1207] |
| `no-stratum-worse` | met; `rdm/tier` untested | met; `rdm/tier` untested |
| `heldout-projects-not-worse` | met: 0.1071 [-0.2750, 0.4560] | met: -0.1229 [-0.2778, 0.0184] |

The minimum detectable difference is 0.2184 for planning and 0.1573 for
implementation. So again this does not show that the formula is no better, only
that the held-out items did not show it to be better.

What the figures suggest:

- **Planning looks worse, if anything.** The difference is below 0 on dev and
  here. The reference did better on both, so for planning the small model
  may cost accuracy. The two were not compared directly.
- **Implementation is about the same.** A small gain could be hidden in the
  interval.
- **A better scorer is not enough.** The reference was not shown to be better
  than today's prompt either. Its gain for the implementation, 0.0609 on dev,
  is gone here.
- **No formula ranks well by itself.** Every combined interval here includes
  0.5: 0.3081 to 0.5957 and 0.4654 to 0.6824 for `formula-local`, 0.4589 to
  0.7264 and 0.4440 to 0.6653 for the reference, for planning and
  implementation.

`formula-local` took 1.2 seconds for a planning rating and 6.4 for an
implementation rating, with a peak memory of 7,652,006,776 bytes. The reference
took 1.9 and 2.0.

### What the formulas cost

Only the reference is paid for:

| Target | Run | Calls | Input tokens | Output tokens | Cost |
|---|---|---|---|---|---|
| planning | dev | 442 | 2.0M | 0.02M | $8.44 |
| planning | held out | 558 | 2.6M | 0.03M | $6.07 |
| implementation | dev | 440 | 6.6M | 0.02M | $26.65 |
| implementation | held out | 558 | 8.9M | 0.03M | $23.79 |
| all | | 1,998 | 20.0M | 0.09M | $64.95 |

Prompt caching was off on dev, where each text is sent once, and on for the
whole held-out run. There the first of the three passes cost $0.068 a call,
because it writes the cache at twice the plain price, and the others $0.006.
