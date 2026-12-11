# Refuter profile replay

`rdm-measure replay-refuter-corpus` asks whether a different refuter profile
(`{model, effort}`) makes the refuter more accurate, and what that costs in
tokens. It replays the findings of the refuter-precision corpus (see
[refuter-precision-corpus.md](refuter-precision-corpus.md)) through the refuter
at two profiles, A (the baseline) and B, with replicates. It scores the paired
decisions against the truth phase 2's judge labels supply (see
[refuter-precision.md](refuter-precision.md)) and against the findings a
reviewer `addressed`.

The replay file it writes is a local artifact, like the corpus and the labels
file. It carries the refuters' rationales, which quote other projects' code and
plans, so it is never committed, and neither is its `.work/` directory. This
page carries aggregates only.

## Method

**Classes, per mode (`code`, `plan`).**

- `addressed`: the finding survived and a reviewer addressed it. Its truth is
  *defect*.
- `refuted`: the refuter dropped it and the judge labelled it. Its truth is the
  judge's verdict.
- `survived`: it survived undispositioned (`open` or `unpersisted`) and the
  judge labelled it. Its truth is the judge's verdict.
- `wont-fix`: a side stratum.
- `unlabelled`: refuted or undispositioned with no judge verdict (not sampled,
  or the judge's call failed). A side stratum, reported as refuted-unlabelled
  and survived-unlabelled.

The headline population is `addressed`, `refuted` and `survived`.

**Selection and weights.** Each class has a fraction (`--fraction
MODE:CLASS=F`, default 1). An item below the finder-confidence floor (the
canonical `survives(finding, null)` is false) has its fraction multiplied by
`--below-floor`. An item is selected when its seeded draw is under its fraction,
so raising a fraction only adds items. Its weight is `1 / (πlabel · πreplay)`:
the judge's inclusion probability (1 for `addressed`) times the replay fraction.

**Pinned context.** Each item's recorded `target` is the context block the
production refuter was given: the item ref, then the commands it ran itself.
Those commands read the current tree, so the replay recovers each command from
the block and pins it.

- Every `show` command runs through `--rdm-bin` with `--at <commit>`: the
  document's recorded commit for a plan item, and for a code item the review's
  `created_commit`, read once per review with `rdm review show`.
- A code item, and a plan item with a source pin, runs in a private
  `git clone --shared --no-checkout` of its repository checked out at the
  recorded head, on the recorded branch when there is one. The source repository
  is never written. The `rdm review source` command becomes `cat` of a source
  report the replay writes in the same shape that command prints: the clone's
  path, base, head, changed files and diff.
- A plan item without a source pin runs in an empty directory.
- The prompt is rendered by the canonical `refutePrompt(mode, dim, finding,
  context)` in `.claude/workflows/lib/review.mjs`, and the verdict schema is the
  canonical `VERDICT_SCHEMA`. Each prompt's sha256 is recorded, so a later
  canonical edit supersedes the calls it changes instead of mixing them in.

Items whose block cannot be parsed, whose review commit cannot be read, or whose
repository or head is unavailable are skipped before any dispatch, and each skip
is counted by reason.

**Replicates.** Each arm replays each item `--replicates` times (at least 3).
The arm's decision is the `refuted` value more than half the replicates return;
a failed replicate counts for neither side. An item is scored when both arms
have a decision.

**Statistics, per mode.**

- False-keep (FK): the weighted share of scored not-defects that the arm kept.
- False-drop (FD): the weighted share of scored defects that the arm refuted.
- `inScope: false`: the weighted share of scored items whose replicate majority
  said `inScope: false`. The canonical prompt grades scope only for a code item
  with a plan command, so the plan-mode rate is near zero by construction.
- Flip rate: the weighted share of items with every replicate valid whose
  replicates disagree.
- Paired ΔFK and ΔFD (B − A), over the same items.
- Discordant pairs `b` (A refutes, B keeps) and `c` (A keeps, B refutes), raw
  counts, with the exact McNemar p.
- Mean tokens per item (input, output, cache read and cache write, averaged over
  an arm's successful replicates), and the paired Δtok per item.
- ΔFK and ΔFD per million additional tokens per item, in percentage points per
  1M. When Δtok's interval contains 0, the ratio's interval is marked not
  informative.
- Intervals are 95% percentile intervals of a cluster bootstrap over reviews
  (`--bootstrap`, default 2000 resamples, seeded from `--seed`). Every statistic
  of a mode is computed on the same resamples, so differences and ratios are
  joint.
- Power: for FK and FD, the Kish effective size of the denominator, the observed
  discordance, and the minimum detectable difference at 80% power and two-sided
  α = 0.05 (Connor's paired formula), with a cluster-aware figure beside it. The
  report states it before any rate: a difference inside the MDD whose interval
  includes 0 reads as could-not-tell, not as no difference.

The report breaks the rates down for the items at or above the finder floor,
where the refuter's decision changes what survives in production, and gives the
side strata's keep rates.

## Isolation

Each call is one `claude -p` with `--safe-mode` (no `CLAUDE.md`, skills, hooks
or plugins), `--no-session-persistence`, `--tools Bash,Read,Grep,Glob`,
`--permission-mode dontAsk`, an `--allowedTools` list of read-only patterns
(`Read`, `Grep`, `Glob`, `git log|diff|show|status`, `cd` and `cat` under the
work directory, and the pinned `rdm … show` commands), and the canonical
`--json-schema`. There is no write tool. The child gets `RDM_ROOT` and loses
`RDM_PROJECT`. Every record counts its permission denials, so a pilot shows
whether the allowlist is too narrow before more is spent.

## The replay file and resume

The replay file (default `<corpus>.replay.jsonl`) is append-only: a header
naming the corpus's sha256, then one record per call with the item, arm,
replicate, prompt and schema sha256, decision, rationale, error, token classes,
cost, turns, duration, permission denials and time. A file written for another
corpus is refused.

- A record is reused when its item, profile, replicate, prompt and schema match
  a planned call and it has a decision. Calls are keyed by profile, not by
  comparison, so a later sweep that shares a profile reuses its calls.
- A failed call is recorded with no decision and its error, and is re-dispatched
  by the next run. It is never scored as a keep.
- Calls run in a seeded random order of reviews, with the two arms interleaved,
  so any finished prefix of a run is a uniformly random subset of the selected
  reviews with both arms balanced, and its `--report` is an honest smaller
  sample.
- `--max-consecutive-failures K` (default 8) stops a run after K failed calls in
  a row (a usage limit fails every call) with exit 3. Re-running the same
  command resumes.

## Running it

**COST WARNING:** a run needs `--max-calls N` and dispatches up to N paid
refuter agents. Always run `--dry-run` with the same flags first: it prints the
population, selection, skips and planned, done and pending calls per class, and
projects the pending tokens from the replay file's measured mean per mode and
profile ("unmeasured" until there are 10 measured calls). It reads reviews and
renders prompts but clones and dispatches nothing.

```sh
cargo run -q -p rdm-devtools --bin rdm-measure -- replay-refuter-corpus \
  --corpus ~/rdm-bench/refuter-precision.jsonl \
  --labels ~/rdm-bench/refuter-precision.labels.jsonl \
  --arm claude-opus-5-5:high --arm claude-opus-5-5:xhigh --replicates 3 --seed 0 \
  --fraction code:refuted=1 --fraction code:survived=1 --fraction code:addressed=0.2 \
  --fraction plan:refuted=0.5 --fraction plan:survived=1 --fraction plan:addressed=0.1 \
  --fraction code:wont-fix=0 --fraction plan:wont-fix=0 \
  --fraction code:unlabelled=0 --fraction plan:unlabelled=0 \
  --rdm-bin <absolute path to a current rdm build> --rdm-root "$RDM_ROOT" \
  --concurrency 4 --out ~/rdm-bench/refuter-precision.replay.jsonl --dry-run
```

Replace `--dry-run` with `--max-calls N` to run, and with `--report` (plus
`--format json` for the machine-readable form) to print the report. `--report`
takes the same flags as the run and dispatches nothing. An arm may be
`preset:NAME`, resolved through `rdm model resolve review-verify` (`preset:none`
for no preset). Clones and source reports live in `--work-dir` (default the
replay file's path with `.jsonl` replaced by `.work`); a clone is removed after
the last call that uses it. Keep the `--rdm-bin` path and the work directory fixed
across a run's invocations: both appear in the prompts, so changing either
supersedes every call.

## Cost

Planning bands, before any measurement: tokens as the instrument counts them
(all four classes), at 100k, 250k and 400k per call. The pilot replaces them.

| Run | Items (code / plan) | Calls (2 arms × 3) | Tokens at 100k / 250k / 400k per call |
|---|---|---|---|
| Every headline item | 1,066 / 1,650 | 16,296 | 1.63 B / 4.07 B / 6.52 B |
| The fractions above | ≈ 436 / ≈ 457 | ≈ 5,360 | 0.54 B / 1.34 B / 2.14 B |
| Pilot: the command above with `--max-calls 240` | ≈ 40 items | 240 | 24 M / 60 M / 96 M |

Planned power of the fractions above (Kish `n_eff` under their weights):

| Mode | Rate | Raw n | n_eff | MDD at 10% discordance | MDD at 5% discordance |
|---|---|---|---|---|---|
| code | FK | 104 | ≈ 98 | ≈ 8.8 pts | ≈ 6.3 pts |
| code | FD | ≈ 332 | ≈ 259 | ≈ 5.5 pts | ≈ 3.9 pts |
| plan | FK | ≈ 172 | ≈ 154 | ≈ 7.1 pts | ≈ 5.0 pts |
| plan | FD | ≈ 285 | ≈ 221 | ≈ 5.9 pts | ≈ 4.2 pts |

Code false-keep cannot do better: the 104 labelled code not-defects are all of
them, and only 30 are at or above the finder floor, so the production-relevant
code false-keep effect is effectively unmeasurable with this corpus.

**Chunked procedure.**

1. Optionally, first resume phase 2's labelling with its recorded flags, so its
   unlabelled items move into the headline.
2. Pilot: run the command above with `--max-calls 240`, then `--report`. Read
   the measured tokens per call, the flip rates, the discordance and the
   permission denials. Widen the allowlist before spending more if denials are
   common.
3. Pick a token budget per usage window; `--dry-run` projects the pending tokens
   from the pilot's measured means.
4. Once per window, re-run the same command with `--max-calls <budget ÷ measured
   mean tokens per call>`. Each chunk extends the random-order prefix, so every
   interim `--report` is valid. Stop when the intervals are narrow enough or the
   budget is spent.

## Pilot

Pending. The pilot has not been run; this section is filled from its
`--report` output, with the flags it ran with.

## Limits

- The judge has a measured sensitivity (its agreement with `addressed`
  findings) but no measured specificity, and it is an Anthropic model like the
  refuter, so it may share the refuter's blind spots.
- The replay runs under `--safe-mode`, so its refuter's context differs from a
  production subagent's.
- Code items' documents are pinned at their review's `created_commit`, which a
  review records at persist time, possibly minutes after its refuters ran.
- The refuter can still run read-only commands of its own that are not pinned.
- McNemar's test is unweighted and ignores clustering; the intervals are
  weighted and cluster-bootstrapped.
- The bootstrap resamples reviews and ignores the labels' stratified sampling.
- Items without a decision in both arms are excluded from every rate.
