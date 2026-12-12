# Refuter effort: review-verify at `high` vs `xhigh`

This page compares the refuter (the `review-verify` role) run on Opus
(`claude-opus-5-5`) at effort `high` against the same model at `xhigh`. It uses
phase 3's replay instrument ([refuter-replay.md](refuter-replay.md)) on the
judge-labelled corpus ([refuter-precision.md](refuter-precision.md)).

**Scope.** The sample is 301 items, so only large effects (about 10 to 25
points, depending on the rate) were detectable. The page reports each effect,
its interval, the sample's power and the token cost. **It does not recommend an
effort setting or change any default.** That decision belongs to a later phase.

**Findings in one paragraph.** `xhigh` used clearly more tokens than `high`: about 2.9 times as
many per item in code mode and about 1.9 times as many in plan mode. Both
differences are far outside their intervals and their minimum detectable
differences. `xhigh` kept fewer non-defects (false-keep was about 15 points
lower in both modes), but each interval reaches zero and each difference is
inside its minimum detectable difference. False-drop barely moved. Every rate
difference here is a **could-not-tell**, not a "no difference": the sample was
too small to detect a change of that size.

All figures are aggregates. The replay records, labels and corpus stay local
under `~/rdm-bench` and are not committed, because they quote other projects'
code and plans. Projects other than rdm are named Project A to H, in descending
order of corpus size.

## What was run

- **Corpus:** sha256 `3b0bf456320a`, 3,767 items (code 1,349, plan 2,418),
  mined from archived review transcripts dated 2026-11-08 to 2026-12-11.

  | Project | Code items | Plan items |
  |---|---|---|
  | Project A | 989 | 1,702 |
  | `rdm` | 76 | 199 |
  | Project B | 109 | 156 |
  | Project C | 72 | 147 |
  | Project D | 43 | 93 |
  | Project E | 31 | 84 |
  | Project F | 24 | 28 |
  | Project G | 3 | 4 |
  | Project H | 2 | 5 |

- **Labels:** sha256 `429cd4ec3f69`. The judge was `claude-fable-5-2` at
  effort `high`. Label fractions: `code:refuted` 1, `code:survived` 0.6,
  `plan:refuted` 1, `plan:survived` 0.25.
- **Arms:** A (baseline) is `claude-opus-5-5` at `high`, the shipped
  review-verify profile. B is `claude-opus-5-5` at `xhigh`.
- **Design:**
  - 3 replicates per item and arm; an arm's decision is the majority of its three.
  - Seed 0.
  - Below-floor multiplier 1.
  - 2,000 bootstrap resamples.
  - Replay fractions (phase 3's design): `code:refuted` 1, `code:survived` 1,
    `code:addressed` 0.2, `plan:refuted` 0.5, `plan:survived` 1,
    `plan:addressed` 0.1, and 0 for `wont-fix` and `unlabelled` in both modes.
- **Item cap:** 300 requested. The sample is the first 217 of 627 reviews in
  the seeded replay order, which hold 301 items. The tool never splits a review.

  | Mode | Selected by fractions | Sample | Scored | Incomplete | Reviews | Calls completed of planned |
  |---|---|---|---|---|---|---|
  | code | 435 | 161 | 161 | 0 | 108 | 966 of 966 |
  | plan | 441 | 140 | 140 | 0 | 109 | 840 of 840 |
  | total | 876 | 301 | 301 | 0 | 217 | 1,806 of 1,806 |

  14 plan items were skipped because their source checkout was unavailable. No
  code item was skipped.
- **Run dates:** the sample's calls are dated 2026-12-11, from 19:53:09Z to
  23:13:08Z.
- **Chunks:** the run took three chunks:
  - A 120-call pilot at concurrency 4 (38.9M tokens).
  - A main chunk at concurrency 12, which made 1,383 calls (360.2M tokens). It
    stopped when its circuit breaker tripped on 8 consecutive `claude exited 1`
    failures with empty stderr. The CLI session's login had lapsed; it was not
    a usage limit.
  - A resume chunk, which made the remaining 325 calls (83.2M tokens) with no
    failures.

  The 22 failed calls (A: code 2, plan 8; B: code 2, plan 10) were
  re-dispatched and completed, and they recorded no tokens. The whole sweep
  used about 482M tokens.
- **Pinning:** every chunk used the same pinned copies of the `rdm` binary and
  of `.claude/workflows/lib/review.mjs`, so no call was superseded.

The invocation (`RDM_ROOT` came from the environment). The pilot used
`--max-calls 120 --concurrency 4`, the other chunks `--concurrency 12`, and the
report replaced `--max-calls` with `--report` (and `--format json` for the JSON
form):

```sh
cargo run -q -p rdm-devtools --bin rdm-measure -- replay-refuter-corpus \
  --corpus "$HOME/rdm-bench/refuter-precision.jsonl" \
  --labels "$HOME/rdm-bench/refuter-precision.labels.jsonl" \
  --out "$HOME/rdm-bench/refuter-precision.replay.jsonl" \
  --arm claude-opus-5-5:high --arm claude-opus-5-5:xhigh --replicates 3 --seed 0 \
  --fraction code:refuted=1 --fraction code:survived=1 --fraction code:addressed=0.2 \
  --fraction plan:refuted=0.5 --fraction plan:survived=1 --fraction plan:addressed=0.1 \
  --fraction code:wont-fix=0 --fraction plan:wont-fix=0 \
  --fraction code:unlabelled=0 --fraction plan:unlabelled=0 \
  --below-floor 1 --max-items 300 \
  --rdm-bin "$HOME/rdm-bench/pinned/rdm" --review-lib "$HOME/rdm-bench/pinned/review.mjs" \
  --concurrency 12 --host-timeout-secs 7200 --max-calls <chunk>
```

## Tokens

Refuter tokens per item are the mean over an arm's three successful replicates,
counting all four classes (input, output, cache read, cache write). They are
weighted over the scored items. Intervals are 95% cluster-bootstrap intervals
over review ids.

| Mode | Arm | Total tokens | Mean per item |
|---|---|---|---|
| code | `high` | 92,254,210 | 177,178 [162,448, 193,178] |
| code | `xhigh` | 269,174,681 | 509,026 [466,294, 553,998] |
| plan | `high` | 41,347,895 | 102,686 [89,373, 117,534] |
| plan | `xhigh` | 79,508,813 | 199,072 [168,475, 232,733] |

| Mode | Paired Δtok per item, `xhigh` − `high` | Ratio of means | Bootstrap-SE MDD | Verdict |
|---|---|---|---|---|
| code | +331,848 [301,597, 364,536] | 2.87× | 45,616 | exceeds |
| plan | +96,385 [75,540, 120,827] | 1.94× | 32,801 | exceeds |

- In total, `high` used 133.6M tokens and `xhigh` 348.7M (2.61×).
- Failed calls recorded 0 tokens in either arm.
- Most of the difference is cache reads, consistent with `xhigh` taking more
  turns over the same context. Mean output tokens per item also roughly doubled (code
  3,608 to 8,114, plan 2,449 to 4,949).
- **The extra cost of `xhigh` is a clear effect in both modes.**

## Power

These are the minimum detectable differences (MDD) for the completed sample, at
80% power and two-sided α = 0.05. Each is computed at the effective size
(Kish n_eff) and observed discordance of its rate's denominator. The paired
binary formula gives the MDD; the bootstrap-SE MDD is (z₀.₉₇₅ + z₀.₈) × the
bootstrap standard error.

| Mode | Rate | n | n_eff | Discordance | MDD | Bootstrap-SE MDD |
|---|---|---|---|---|---|---|
| code | false-keep | 36 | 33.8 | 27.3% | 24.3 pts | 23.9 pts |
| code | false-drop | 125 | 95.1 | 1.2% | 3.2 pts | 1.8 pts |
| code | tokens per item | 161 | 114.3 | n/a | n/a | 45,616 tokens |
| plan | false-keep | 61 | 54.8 | 28.4% | 19.7 pts | 22.2 pts |
| plan | false-drop | 79 | 62.6 | 17.6% | 14.6 pts | 14.5 pts |
| plan | tokens per item | 140 | 94.4 | n/a | n/a | 32,801 tokens |

The sample could detect a false-keep difference of only about 20 to 24 points.
In plan mode it could detect a false-drop difference of about 15 points. In
code mode, where the refuter almost never drops a real defect, the false-drop
MDD is a few points. A rate difference inside its MDD, with an interval that
includes 0, reads as **could not tell**, not as no difference.

## Precision

- **False-keep (FK):** among findings the judge calls *not* a defect, the share
  the refuter keeps.
- **False-drop (FD):** among findings the judge calls a defect, the share the
  refuter drops.

Each arm's rates:

| Mode | Arm | False-keep | False-drop |
|---|---|---|---|
| code | `high` | 59.8% [41.8%, 76.8%] | 5.0% [1.6%, 9.6%] |
| code | `xhigh` | 44.7% [26.0%, 62.9%] | 5.2% [1.8%, 9.6%] |
| plan | `high` | 33.8% [20.0%, 47.8%] | 26.7% [15.3%, 39.0%] |
| plan | `xhigh` | 18.9% [7.6%, 31.0%] | 24.4% [13.8%, 35.9%] |

The paired differences below are **`high` − `xhigh`**. The tool reports
`xhigh` − `high` (B − A). This page negates it and swaps the interval bounds,
which is exact for a percentile interval. A positive ΔFK means `high` keeps
more non-defects than `xhigh`.

| Mode | ΔFK (`high` − `xhigh`) | ΔFK vs MDD | ΔFD (`high` − `xhigh`) | ΔFD vs MDD | b / c (all) | McNemar p |
|---|---|---|---|---|---|---|
| code | +15.2 pts [−1.2, +31.6] | inside (24.3) / inside (23.9) | −0.2 pts [−1.5, +1.1] | inside (3.2) / inside (1.8) | 4 / 10 | 0.180 |
| plan | +14.9 pts [0.0, +30.7] | inside (19.7) / inside (22.2) | +2.3 pts [−7.6, +12.6] | inside (14.6) / inside (14.5) | 10 / 20 | 0.099 |

- In the "vs MDD" columns, the first verdict compares the difference with the
  MDD and the second with the bootstrap-SE MDD.
- `b` counts items where `high` refutes and `xhigh` keeps. `c` counts items
  where `high` keeps and `xhigh` refutes. These are raw counts.
- Among non-defects, b / c is 2 / 8 in code and 3 / 12 in plan. Among defects
  it is 2 / 2 in code and 7 / 8 in plan.

**What this shows.**

- `xhigh`'s point estimates are lower than `high`'s for false-keep by about 15
  points in both modes.
- In both modes that difference is inside the MDD, and the interval reaches
  zero (plan's lower bound is exactly 0.0).
- The false-drop differences are small and well inside their MDDs.

All four rate differences are could-not-tell.

## Per million tokens

This table gives the change in each rate per million additional `xhigh` tokens
per item, in percentage points. It uses the tool's sign (`xhigh` − `high`), so a
negative value means `xhigh` has the lower rate. Both modes' estimates are
informative, since Δtok's interval excludes 0.

| Mode | ΔFK per 1M | ΔFD per 1M |
|---|---|---|
| code | −45.7 [−95.5, +3.4] | +0.5 [−3.4, +4.5] |
| plan | −154.2 [−322.1, 0.0] | −23.8 [−142.4, +78.4] |

Every interval reaches or crosses zero, which matches the could-not-tell
verdicts above.

## rdm stratum

rdm is reported as its own stratum because its refute rate is an outlier in
the corpus. In this sample, though, **rdm has 0 code items and 7 plan items**
(5 reviews; 1 labelled non-defect and 6 labelled defects). Its precision MDDs
are therefore **not estimable**, and this sample says nothing about rdm's
precision at either effort.

| Mode | Stratum | n (FK; FD) | FK `high` / `xhigh` | FD `high` / `xhigh` | ΔFK, ΔFD (`high` − `xhigh`) | Mean tokens `high` / `xhigh` | Δtok (`xhigh` − `high`) | FK / FD MDD |
|---|---|---|---|---|---|---|---|---|
| code | all projects | 36; 125 | 59.8% / 44.7% | 5.0% / 5.2% | +15.2 pts [−1.2, +31.6]; −0.2 pts [−1.5, +1.1] | 177,178 / 509,026 | +331,848 [301,597, 364,536] | 24.3 / 3.2 pts |
| code | `rdm` | 0; 0 | n/a | n/a | n/a | n/a | n/a | not estimable |
| plan | all projects | 61; 79 | 33.8% / 18.9% | 26.7% / 24.4% | +14.9 pts [0.0, +30.7]; +2.3 pts [−7.6, +12.6] | 102,686 / 199,072 | +96,385 [75,540, 120,827] | 19.7 / 14.6 pts |
| plan | `rdm` | 1; 6 | 0.0% / 0.0% | 6.2% / 6.2% | 0.0 pts; 0.0 pts (no discordant pairs) | 77,063 / 113,809 | +36,745 [16,398, 49,211] | not estimable |

- rdm's plan rates had no discordant pairs, so every bootstrap resample gives
  the same Δ and the bootstrap-SE MDD is 0. The tool reports any MDD that is
  zero or non-finite (a stratum of one review, or one with no discordant pairs)
  as not estimable, with verdict `n/a`. This applies to rdm's plan rates and to
  the single-item Project E (code) and Project F (plan) token rows in the
  appendix.
- rdm's plan Δtok exceeds its bootstrap-SE MDD (23,025 tokens). However, it
  rests on 7 items (n_eff 4.7), so it is only an indication.

## At or above the finder floor

These are the items whose refuter decision changes production survival.
Below-floor items are in the headline above, with the same weights; this
breakdown separates them out.

| Mode | Arm | False-keep | False-drop | n (FK; FD) |
|---|---|---|---|---|
| code | `high` | 64.7% [0.0%, 100.0%] | 4.1% [0.0%, 9.7%] | 5; 60 |
| code | `xhigh` | 47.1% [0.0%, 100.0%] | 4.4% [0.4%, 10.2%] | 5; 60 |
| plan | `high` | 42.9% [11.1%, 75.0%] | 24.4% [11.1%, 39.0%] | 12; 45 |
| plan | `xhigh` | 28.6% [0.0%, 61.5%] | 19.9% [8.3%, 34.1%] | 12; 45 |

The paired differences, as `high` − `xhigh`:

| Mode | ΔFK | FK MDD | ΔFD | FD MDD |
|---|---|---|---|---|
| code | +17.6 pts [0.0, +66.7] | 41.1 pts | −0.4 pts [−1.2, 0.0] | 2.2 pts |
| plan | +14.3 pts [0.0, +40.0] | 28.7 pts | +4.5 pts [−7.4, +16.7] | 16.7 pts |

- Every difference is inside its MDD.
- Code false-keep at or above the floor rests on 5 items, so its interval spans
  0 to 100%.
- Code's FK intervals use 1,985 resamples: 15 resamples drew no non-defect at
  or above the floor.

## Limits

- **Unlabelled items are not scored.** Phase 2 left 286 items unlabelled
  because the judge (`claude-fable-5-2`) hit its usage limit; it was not
  expected to reset until 2026-12-16. These items are not in the sample (their
  replay fractions are 0). Labelling was not resumed during the sweep, because
  new labels would reclassify items and shift the review-order sample.
- **Below-floor items.** Code 417 of 1,349 and plan 997 of 2,418 corpus items
  are below the finder-confidence floor. Their refuter decision does not change
  production survival. They are in the headline and separated out in
  [At or above the finder floor](#at-or-above-the-finder-floor).
- **Code false-keep has a thin base.** The whole corpus has at most 104
  labelled code non-defects (69 refuted, 35 survived), 30 of them at or above
  the floor. The sample holds 36, and 5 of them are at or above the floor.
- **The sample is a whole-review prefix.** It is the first 217 reviews in the
  seeded replay order, capped at 300 items. Items keep their phase 3 weights,
  1/(π_label · π_replay). The prefix includes each review with the same
  probability, so the weights' common scale cancels in every rate. A later run
  with a larger `--max-items` extends the same sample and reuses every
  completed call.
- **The rdm stratum is not estimable** in this sample: 0 code items and 7 plan
  items.
- **The judge is not independent.** It has measured sensitivity (about 90%)
  but no measured specificity. It is an Anthropic model like the refuter, so it
  may share the refuter's blind spots.
- **The replay context differs from production.**
  - The replay runs under `--safe-mode` (no CLAUDE.md, skills, hooks or
    plugins).
  - Code items' documents are pinned at the review's `created_commit`, which
    may be minutes after the original refuters ran.
  - The refuter can still run commands of its own that are not pinned.
- **The statistics have known simplifications.**
  - McNemar's test is unweighted and ignores clustering; the intervals are
    cluster-bootstrapped and weighted.
  - The bootstrap resamples reviews and ignores the labels' stratified
    sampling design.
  - Items without a decision in both arms are excluded from every rate. In
    this run there were none.

## Appendix: full report

This is the `--report` Markdown output, verbatim except that:

- other projects' names are replaced by their labels, and their rows are
  sorted by label;
- headings are demoted to nest under this section.

The tool's signs are B − A, that is `xhigh` − `high`.

### Refuter profile replay

#### Header

- Corpus: sha256 `3b0bf456320a`, mined 2026-11-08T17:52:53.564Z to 2026-12-11T04:55:38.060Z; items: code 1,349, plan 2,418.
  - Project A: code 989, plan 1,702.
  - Project B: code 109, plan 156.
  - Project C: code 72, plan 147.
  - Project D: code 43, plan 93.
  - Project E: code 31, plan 84.
  - Project F: code 24, plan 28.
  - Project G: code 3, plan 4.
  - Project H: code 2, plan 5.
  - Project `rdm`: code 76, plan 199.
- Labels: sha256 `429cd4ec3f69`, judge `claude-fable-5-2` at effort `high`; label fractions `code:refuted` 1, `code:survived` 0.6, `plan:refuted` 1, `plan:survived` 0.25.
- Arm A (baseline): `claude-opus-5-5` at effort `high`. Arm B: `claude-opus-5-5` at effort `xhigh`.
- Replicates 3, seed 0, bootstrap resamples 2000, below-floor multiplier 1.
- Replay fractions: `code:addressed` 0.2, `code:refuted` 1, `code:survived` 1, `code:unlabelled` 0, `code:wont-fix` 0, `plan:addressed` 0.1, `plan:refuted` 0.5, `plan:survived` 1, `plan:unlabelled` 0, `plan:wont-fix` 0.
- Replay calls dated 2026-12-11T19:53:09.983Z to 2026-12-11T23:13:08.948Z.
- Item cap: 300 requested; 301 items in 217 of 627 reviews in replay order.
- Calls completed 1,806 of 1,806 planned (code 966 of 966, plan 840 of 840).

| Mode | Selected | Sample | Skipped (context / review commit / checkout) | Calls A done / failed | Calls B done / failed | Complete | Scored | Incomplete | Reviews |
|---|---|---|---|---|---|---|---|---|---|
| code | 435 | 161 | 0 / 0 / 0 | 483 / 2 | 483 / 2 | 161 | 161 | 0 | 108 |
| plan | 441 | 140 | 0 / 0 / 14 | 420 / 8 | 420 / 10 | 140 | 140 | 0 | 109 |

Denominators (raw n, weighted population):

- code: false-keep n = 36, weighted 44.0; false-drop n = 125, weighted 376.3; `inScope: false` and tokens n = 161, weighted 420.3; flip A n = 161, weighted 420.3; flip B n = 161, weighted 420.3.
- plan: false-keep n = 61, weighted 148.0; false-drop n = 79, weighted 524.0; `inScope: false` and tokens n = 140, weighted 672.0; flip A n = 140, weighted 672.0; flip B n = 140, weighted 672.0.

#### Power

Minimum detectable difference (B − A) at 80% power, two-sided α = 0.05, at the effective size and observed discordance of each rate's denominator.

| Mode | Rate | n | n_eff | Discordance | MDD | Bootstrap-SE MDD |
|---|---|---|---|---|---|---|
| code | false-keep | 36 | 33.8 | 27.3% | 24.3 pts | 23.9 pts |
| code | false-drop | 125 | 95.1 | 1.2% | 3.2 pts | 1.8 pts |
| code | tokens per item | 161 | 114.3 | n/a | n/a (paired binary only) | 45,616 tokens |
| plan | false-keep | 61 | 54.8 | 28.4% | 19.7 pts | 22.2 pts |
| plan | false-drop | 79 | 62.6 | 17.6% | 14.6 pts | 14.5 pts |
| plan | tokens per item | 140 | 94.4 | n/a | n/a (paired binary only) | 32,801 tokens |

A difference inside the MDD whose interval includes 0 reads as could-not-tell, not as no difference.

#### Error rates

Each with its 95% cluster-bootstrap interval over review ids.

| Mode | Arm | False-keep | False-drop | `inScope: false` | Flip |
|---|---|---|---|---|---|
| code | A | 59.8% [41.8%, 76.8%] (2,000 resamples) | 5.0% [1.6%, 9.6%] (2,000 resamples) | 2.3% [0.7%, 4.1%] (2,000 resamples) | 4.8% [2.1%, 8.3%] (2,000 resamples) |
| code | B | 44.7% [26.0%, 62.9%] (2,000 resamples) | 5.2% [1.8%, 9.6%] (2,000 resamples) | 2.5% [0.8%, 4.3%] (2,000 resamples) | 12.1% [7.3%, 17.7%] (2,000 resamples) |
| plan | A | 33.8% [20.0%, 47.8%] (2,000 resamples) | 26.7% [15.3%, 39.0%] (2,000 resamples) | 4.5% [0.9%, 9.2%] (2,000 resamples) | 25.3% [16.7%, 34.1%] (2,000 resamples) |
| plan | B | 18.9% [7.6%, 31.0%] (2,000 resamples) | 24.4% [13.8%, 35.9%] (2,000 resamples) | 1.8% [0.3%, 3.8%] (2,000 resamples) | 14.9% [8.8%, 22.1%] (2,000 resamples) |

Plan-mode `inScope: false`: the canonical refuter prompt asks for `inScope` only in code mode with an approved plan (or a follow-up), so the plan-mode rate is near zero by construction.

#### Paired (B − A)

`b`: A refutes and B keeps; `c`: A keeps and B refutes (raw counts).

| Mode | b / c (all) | b / c (defects) | b / c (not defects) | McNemar p (exact) | ΔFK | ΔFD | ΔFK vs MDD | ΔFD vs MDD |
|---|---|---|---|---|---|---|---|---|
| code | 4 / 10 | 2 / 2 | 2 / 8 | 0.1796 | -15.2 pts [-31.6 pts, +1.2 pts] (2,000 resamples) | +0.2 pts [-1.1 pts, +1.5 pts] (2,000 resamples) | inside / inside | inside / inside |
| plan | 10 / 20 | 7 / 8 | 3 / 12 | 0.0987 | -14.9 pts [-30.7 pts, +0.0 pts] (2,000 resamples) | -2.3 pts [-12.6 pts, +7.6 pts] (2,000 resamples) | inside / inside | inside / inside |

Each verdict compares |Δ| with the MDD, then with the bootstrap-SE MDD: `exceeds` or `inside` (`n/a` when the MDD is not estimable).

#### Tokens

Mean tokens per item over an arm's successful replicates (all four classes), weighted over the scored items.

| Mode | Arm | Mean per item | Input | Output | Cache read | Cache write | Total tokens | Tokens on failed calls |
|---|---|---|---|---|---|---|---|---|
| code | A | 177,178 [162,448, 193,178] (2,000 resamples) | 21 | 3,608 | 158,218 | 15,331 | 92,254,210 | 0 |
| code | B | 509,026 [466,294, 553,998] (2,000 resamples) | 39 | 8,114 | 469,474 | 31,399 | 269,174,681 | 0 |
| plan | A | 102,686 [89,373, 117,534] (2,000 resamples) | 12 | 2,449 | 88,481 | 11,744 | 41,347,895 | 0 |
| plan | B | 199,072 [168,475, 232,733] (2,000 resamples) | 17 | 4,949 | 174,748 | 19,358 | 79,508,813 | 0 |

- code: paired Δtok per item (B − A) 331,848 [301,597, 364,536] (2,000 resamples); bootstrap-SE MDD 45,616: exceeds.
- plan: paired Δtok per item (B − A) 96,385 [75,540, 120,827] (2,000 resamples); bootstrap-SE MDD 32,801: exceeds.

#### Per million tokens

The change in each rate per million additional tokens per item, in percentage points per 1M additional tokens per item.

| Mode | ΔFK per 1M | ΔFD per 1M | Note |
|---|---|---|---|
| code | -45.7 [-95.5, +3.4] (2,000 resamples) | +0.5 [-3.4, +4.5] (2,000 resamples) |  |
| plan | -154.2 [-322.1, +0.0] (2,000 resamples) | -23.8 [-142.4, +78.4] (2,000 resamples) |  |

#### By project

The headline population split by the corpus `project` of each item, beside all projects. A project's intervals and MDDs rest on its own items only.

##### code

| Project | n (FK; FD) | FK A / B | FD A / B | ΔFK | ΔFD | Mean tokens A / B | Δtok | FK MDD | FD MDD | ΔFK vs MDD | ΔFD vs MDD | Δtok vs bootstrap-SE MDD |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| all projects | 36; 125 | 59.8% / 44.7% | 5.0% / 5.2% | -15.2 pts [-31.6 pts, +1.2 pts] | +0.2 pts [-1.1 pts, +1.5 pts] | 177,178 / 509,026 | 331,848 [301,597, 364,536] | 24.3 pts | 3.2 pts | inside / inside | inside / inside | exceeds |
| Project A | 33; 99 | 61.8% / 45.5% | 6.0% / 6.6% | -16.3 pts [-33.1 pts, +0.8 pts] | +0.6 pts [-0.8 pts, +2.3 pts] | 190,215 / 549,595 | 359,380 [323,297, 398,898] | 23.9 pts | 3.7 pts | inside / inside | inside / inside | exceeds |
| Project B | 3; 13 | 33.3% / 33.3% | 2.4% / 2.4% | +0.0 pts [-100.0 pts, +100.0 pts] | +0.0 pts [+0.0 pts, +0.0 pts] | 125,893 / 389,125 | 263,232 [212,378, 316,710] | not estimable | not estimable | n/a / inside | n/a / n/a | exceeds |
| Project C | 0; 3 | n/a / n/a | 0.0% / 0.0% | n/a n/a | +0.0 pts [+0.0 pts, +0.0 pts] | 219,718 / 495,333 | 275,615 [146,388, 433,500] | not estimable | not estimable | n/a / n/a | n/a / n/a | exceeds |
| Project D | 0; 5 | n/a / n/a | 0.0% / 0.0% | n/a n/a | +0.0 pts [+0.0 pts, +0.0 pts] | 98,873 / 314,553 | 215,680 [117,599, 295,596] | not estimable | not estimable | n/a / n/a | n/a / n/a | exceeds |
| Project E | 0; 1 | n/a / n/a | 0.0% / 0.0% | n/a n/a | +0.0 pts [+0.0 pts, +0.0 pts] | 137,229 / 360,402 | 223,173 [223,173, 223,173] | not estimable | not estimable | n/a / n/a | n/a / n/a | n/a |
| Project F | 0; 4 | n/a / n/a | 10.7% / 0.0% | n/a n/a | -10.7 pts [-100.0 pts, +0.0 pts] | 131,948 / 297,185 | 165,237 [151,252, 249,963] | not estimable | not estimable | n/a / n/a | n/a / inside | exceeds |

##### plan

| Project | n (FK; FD) | FK A / B | FD A / B | ΔFK | ΔFD | Mean tokens A / B | Δtok | FK MDD | FD MDD | ΔFK vs MDD | ΔFD vs MDD | Δtok vs bootstrap-SE MDD |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| all projects | 61; 79 | 33.8% / 18.9% | 26.7% / 24.4% | -14.9 pts [-30.7 pts, +0.0 pts] | -2.3 pts [-12.6 pts, +7.6 pts] | 102,686 / 199,072 | 96,385 [75,540, 120,827] | 19.7 pts | 14.6 pts | inside / inside | inside / inside | exceeds |
| Project A | 54; 58 | 31.2% / 18.8% | 26.8% / 26.8% | -12.5 pts [-29.2 pts, +4.2 pts] | +0.0 pts [-12.7 pts, +11.9 pts] | 101,982 / 197,732 | 95,749 [76,731, 116,643] | 20.8 pts | 17.8 pts | inside / inside | inside / inside | exceeds |
| Project B | 4; 3 | 20.0% / 0.0% | 100.0% / 66.7% | -20.0 pts [-100.0 pts, +0.0 pts] | -33.3 pts [-100.0 pts, +0.0 pts] | 70,560 / 136,830 | 66,270 [44,791, 105,004] | not estimable | not estimable | n/a / inside | n/a / inside | exceeds |
| Project C | 0; 3 | n/a / n/a | 33.3% / 33.3% | n/a n/a | +0.0 pts [+0.0 pts, +0.0 pts] | 189,542 / 544,458 | 354,917 [336,899, 363,926] | not estimable | not estimable | n/a / n/a | n/a / n/a | exceeds |
| Project D | 2; 3 | 100.0% / 50.0% | 0.0% / 0.0% | -50.0 pts [-100.0 pts, +0.0 pts] | +0.0 pts [+0.0 pts, +0.0 pts] | 111,628 / 135,548 | 23,920 [4,774, 43,321] | not estimable | not estimable | n/a / inside | n/a / n/a | inside |
| Project E | 0; 5 | n/a / n/a | 35.3% / 11.8% | n/a n/a | -23.5 pts [-71.4 pts, +33.3 pts] | 74,545 / 104,502 | 29,957 [7,368, 46,320] | not estimable | not estimable | n/a / n/a | n/a / inside | exceeds |
| Project F | 0; 1 | n/a / n/a | 0.0% / 0.0% | n/a n/a | +0.0 pts [+0.0 pts, +0.0 pts] | 104,241 / 160,615 | 56,374 [56,374, 56,374] | not estimable | not estimable | n/a / n/a | n/a / n/a | n/a |
| `rdm` | 1; 6 | 0.0% / 0.0% | 6.2% / 6.2% | +0.0 pts [+0.0 pts, +0.0 pts] | +0.0 pts [+0.0 pts, +0.0 pts] | 77,063 / 113,809 | 36,745 [16,398, 49,211] | not estimable | not estimable | n/a / n/a | n/a / n/a | exceeds |

#### Breakdowns

##### At or above the finder-confidence floor

The items whose refuter decision changes production survival.

| Mode | Arm | False-keep | False-drop | Denominators (FK; FD) |
|---|---|---|---|---|
| code | A | 64.7% [0.0%, 100.0%] (1,985 resamples) | 4.1% [0.0%, 9.7%] (2,000 resamples) | n = 5, weighted 5.7; n = 60, weighted 271.3 |
| code | B | 47.1% [0.0%, 100.0%] (1,985 resamples) | 4.4% [0.4%, 10.2%] (2,000 resamples) | n = 5, weighted 5.7; n = 60, weighted 271.3 |
| plan | A | 42.9% [11.1%, 75.0%] (2,000 resamples) | 24.4% [11.1%, 39.0%] (2,000 resamples) | n = 12, weighted 28.0; n = 45, weighted 402.0 |
| plan | B | 28.6% [0.0%, 61.5%] (2,000 resamples) | 19.9% [8.3%, 34.1%] (2,000 resamples) | n = 12, weighted 28.0; n = 45, weighted 402.0 |

- code at or above the floor: ΔFK -17.6 pts [-66.7 pts, +0.0 pts] (1,985 resamples); ΔFD +0.4 pts [+0.0 pts, +1.2 pts] (2,000 resamples).
- plan at or above the floor: ΔFK -14.3 pts [-40.0 pts, +0.0 pts] (2,000 resamples); ΔFD -4.5 pts [-16.7 pts, +7.4 pts] (2,000 resamples).

##### Side strata

Not in the headline: no truth is known for them.

| Mode | Stratum | n | Keep rate A | Keep rate B | Discordance |
|---|---|---|---|---|---|
| code | wont-fix | 0 | n/a | n/a | n/a |
| code | refuted-unlabelled | 0 | n/a | n/a | n/a |
| code | survived-unlabelled | 0 | n/a | n/a | n/a |
| plan | wont-fix | 0 | n/a | n/a | n/a |
| plan | refuted-unlabelled | 0 | n/a | n/a | n/a |
| plan | survived-unlabelled | 0 | n/a | n/a | n/a |

#### Limits

- The labels' judge has a measured sensitivity (its agreement with `addressed` findings) but no measured specificity, and it is an Anthropic model like the refuter, so it may share the refuter's blind spots.
- The replay runs under `--safe-mode` (no CLAUDE.md, skills, hooks or plugins), so its refuter's context differs from a production subagent's.
- Code items' documents are pinned at their review's `created_commit`, which a review records at persist time, possibly minutes after its refuters ran.
- The refuter can still run commands of its own that are not pinned.
- McNemar's test is unweighted and ignores clustering; the intervals are cluster-bootstrapped and weighted.
- The bootstrap resamples reviews and ignores the labels' stratified sampling design.
- Items without a decision in both arms are excluded from every rate.

