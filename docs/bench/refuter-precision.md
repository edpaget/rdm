# Refuter precision: judge labels

The refuter drops a finding when it decides the finding is wrong. Nobody ever
sees a dropped finding, so the transcripts alone cannot say how often the
refuter dropped a real defect. Survived findings that were never dispositioned
(`open` or `unpersisted`) are just as unlabelled.

`rdm-measure label-refuter-corpus` labels those findings with a stronger
judge. It reads the corpus that `mine-refuter-corpus --corpus precision` mines
(see [refuter-precision-corpus.md](refuter-precision-corpus.md)). It measures
the judge against the findings a reviewer already dispositioned, so every later
report can quote how far the judge itself can be trusted.

The labels file is a local artifact, like the corpus. It carries the judge's
rationales, which quote other projects' code and plans, so it is never
committed. This page carries aggregates only.

The next step, scoring a refuter profile against these labels, is
[refuter-replay.md](refuter-replay.md).

## Method

**Strata.** Every corpus item falls into exactly one stratum, per mode (`code`
or `plan`):

| Stratum | Items | Set |
|---|---|---|
| `<mode>:refuted` | the refuter dropped the finding | label |
| `<mode>:survived` | it survived, with an `open` or `unpersisted` disposition | label |
| `<mode>:addressed` | it survived and the reviewer fixed it | calibration |
| `<mode>:wont-fix` | it survived and the reviewer declined it | calibration |

The judge labels the *label set*. The *calibration set* measures the judge.

**One blind verdict per item.** Each judged item gets one headless `claude -p`
call, through the same bounded worker pool the refuter replay uses. The judge
answers one question: is the finding a real defect in the artifact as it stands
at that revision, one that should be changed? The prompt carries:

- the review dimension and target;
- the finding's category, concern, severity, path, line range, location,
  quote, what fails, why and recommendation;
- for a code item, the cited excerpt, with the working directory set to a
  checkout of the repository at the reviewed head;
- for a plan item, the full document text as it was reviewed, with the working
  directory set to a checkout of the implementation source at its pinned head
  when the plan has one.

The prompt never carries the refuter's verdict, rationale, model or effort,
the finding's id or confidence, the review, the project or the disposition.

**Isolation.** The judge runs with `--safe-mode` (no user or project
`CLAUDE.md`, memory, plugins, hooks or skills), `--tools Read,Grep,Glob` (no
tools at all when there is no checkout), `--no-session-persistence` and the
answer's `--json-schema`. A checkout is a private extraction of the pinned
head: the head's tree is read into a private index file and checked out under a
temporary directory. The repository's own index, `HEAD`, worktree list and
files are never touched. Each `(repository, head)` is extracted once and
removed when its last item finishes. A plan item whose source pin cannot be
resolved or extracted is judged on the document alone (`context: "document"`,
with a `checkoutError`).

**Answer order.** The two answers ("real defect" and "not a real defect") are
shown in an order drawn per item from the seed, and the judge's `A`/`B` is
mapped back through it. Each record keeps its `answerOrder`.

**Sampling.** Each label-set item is kept with probability `f`, its stratum's
fraction (`--fraction`, default 1): Poisson sampling on a seeded hash of the
item id. Its record carries `f` as `inclusionProbability`, so a scorer can
weight it by `1 / f`. Each calibration stratum is a simple random sample of
`--calibration-size` items (default every item), and each carries
`min(n, N) / N`. Every draw is `sha256(seed, domain, id)`, with no RNG state, so
the same seed selects the same items and shows the same orders.

**Calibration.** Every `addressed` finding is a real defect, so the judge's
agreement on that set is its *sensitivity*: how often it recognises a real
defect. The header gives it per mode with a 95% Wilson score interval, the item
count, the unlabelled count and the number of distinct reviews the items come
from. `wont-fix` is reported apart, as the judge's defect rate there, because a
`wont-fix` finding may be valid but deferred, or rejected.

**Failures stay unlabelled.** A non-zero exit, a non-JSON body, an answer that
is not `A` or `B`, or a code item whose checkout cannot be extracted records
`verdict: null` with the error. It is never counted as "not a defect", and the
header counts it as unlabelled.

**Tokens.** Every record carries its call's input, output, cache-read and
cache-write tokens and its reported cost. The header sums them for the label
set, the calibration set and in total, so the cost of labelling is known before
the corpus grows.

## The judge

The default judge is `claude-fable-5-2` at effort `high`, against the
refuter's `claude-opus-5-5`. It is an Anthropic model, from the same provider as
the refuter, so it may share the refuter's blind spots. That is why its
agreement with real `addressed` dispositions is measured and quoted rather than
assumed. For some items (those the corpus records as refuted by
`claude-fable-5-2`) the judge is also the refuter's own model. The judge never
sees that decision, and the header counts these items per stratum
(`refuterIsJudgeModel`).

## Running it

**COST WARNING:** a run without `--dry-run` or `--report` dispatches one paid
agent per judged item. Always run `--dry-run` with the same flags first; it
prints each stratum's population, inclusion probability and selected count and
the total number of calls, and extracts and dispatches nothing.

```sh
cargo run -q -p rdm-devtools --bin rdm-measure -- label-refuter-corpus \
  --corpus ~/rdm-bench/refuter-precision.jsonl \
  --judge-model claude-fable-5-2 --judge-effort high \
  --fraction code:refuted=1 --fraction plan:refuted=1 \
  --fraction code:survived=0.6 --fraction plan:survived=0.25 \
  --calibration-size 200 --seed 0 --concurrency 4 \
  --out ~/rdm-bench/refuter-precision.labels.jsonl --dry-run
```

Drop `--dry-run` to run it. Without `--out`, the labels file is written beside
the corpus as `<corpus>.labels.jsonl`. `--work-dir DIR` chooses where checkouts
are extracted (default: the system temp dir); at most about `--concurrency`
trees are live at once.

Each finished call is appended at once to `<out>.journal`. If a run is
interrupted, or finishes with unlabelled items (a rate limit, say), re-run it
with the same flags: it reuses every journalled verdict and re-dispatches only
the absent or unlabelled items. A journal written with other flags is refused.
The journal is removed once every judged item is labelled.

Print the report, which reads only the labels file's header:

```sh
cargo run -q -p rdm-devtools --bin rdm-measure -- label-refuter-corpus \
  --report ~/rdm-bench/refuter-precision.labels.jsonl
```

## Results

Run on 2026-12-11 through `claude -p` on a subscription. The run stopped short
of its sample when the judge model's usage limit ran out: 1,184 of the 1,470
selected items have a verdict and 286 are unlabelled (see Limits). A re-run
with the same flags re-dispatches only the unlabelled items and regenerates
this section.

```sh
cargo run -q -p rdm-devtools --bin rdm-measure -- label-refuter-corpus \
  --corpus ~/rdm-bench/refuter-precision.jsonl --judge-model claude-fable-5-2 --judge-effort high --fraction code:refuted=1 --fraction plan:refuted=1 --fraction code:survived=0.6 --fraction plan:survived=0.25 --calibration-size 200 --seed 0 --concurrency 4 --out ~/rdm-bench/refuter-precision.labels.jsonl
```

The `--report` output for that labels file:

### Judge

- Judge: `claude-fable-5-2` at effort `high` (provider: anthropic).
- The judge is an Anthropic model, from the same provider as the refuter whose decisions it grades, so it may share the refuter's blind spots; that is why its agreement with real `addressed` dispositions is measured here rather than assumed.
- For 136 of the 1,470 judged items the judge is also the model that originally refuted the finding; it never sees that decision.

### Corpus and sampling

- Corpus: 3,767 items (sha256 `3b0bf456320a`), schema 2.
- Seed: 0.
- Label fractions: `code:refuted` 1, `code:survived` 0.6, `plan:refuted` 1, `plan:survived` 0.25.
- Calibration sample: 200 per stratum.

### Calibration

Agreement with `addressed` dispositions (every one is a real defect), so this is the judge's sensitivity: how often it recognises a real defect.

| Mode | n | Agree | Rate | 95% interval (Wilson) | Unlabelled | Distinct reviews |
|---|---|---|---|---|---|---|
| code | 153 | 139 | 90.8% | [85.2%, 94.5%] | 47 | 126 |
| plan | 169 | 149 | 88.2% | [82.4%, 92.2%] | 31 | 146 |

The judge's defect rate on `wont-fix` findings, reported apart because `wont-fix` mixes valid-but-deferred findings with rejected ones:

| Mode | n | Called defect | Rate | 95% interval (Wilson) | Unlabelled |
|---|---|---|---|---|---|
| code | 50 | 34 | 68.0% | [54.2%, 79.2%] | 14 |
| plan | 11 | 8 | 72.7% | [43.4%, 90.3%] | 22 |

### Labels by stratum

| Stratum | Population | Inclusion probability | Selected | Defect | Not defect | Unlabelled | Context |
|---|---|---|---|---|---|---|---|
| `code:refuted` | 107 | 1.000 | 107 | 21 | 69 | 17 | checkout 107 |
| `code:survived` | 390 | 0.600 | 230 | 153 | 35 | 42 | checkout 230 |
| `plan:refuted` | 436 | 1.000 | 436 | 88 | 271 | 77 | document+checkout 268, document 168, checkout errors 5 |
| `plan:survived` | 822 | 0.250 | 200 | 128 | 36 | 36 | document+checkout 137, document 63, checkout errors 9 |
| `code:addressed` | 788 | 0.254 | 200 | 139 | 14 | 47 | checkout 200 |
| `code:wont-fix` | 64 | 1.000 | 64 | 34 | 16 | 14 | checkout 64 |
| `plan:addressed` | 1,127 | 0.177 | 200 | 149 | 20 | 31 | document+checkout 160, document 40, checkout errors 5 |
| `plan:wont-fix` | 33 | 1.000 | 33 | 8 | 3 | 22 | document+checkout 29, document 4 |

### Tokens

| Set | Calls | Input | Output | Cache read | Cache write | Cost (USD, list) |
|---|---|---|---|---|---|---|
| label | 973 | 5,994 | 2,571,399 | 57,874,582 | 16,973,673 | $386.06 |
| calibration | 497 | 3,044 | 1,081,659 | 26,130,987 | 8,648,842 | $186.90 |
| total | 1,470 | 9,038 | 3,653,058 | 84,005,569 | 25,622,515 | $572.96 |

## Limits

- The run is incomplete. 286 of the 1,470 selected items (19%) are
  unlabelled because the judge's usage limit ran out, not at random: they are
  the items the run reached last. Every stratum is still mostly labelled except
  `plan:wont-fix` (11 of 33), which nothing downstream reads.
- The share of refuted findings the judge labels `defect` is a biased estimate
  of how often the refuter drops a real defect, and the direction of the bias
  is unknown. Two judge errors pull it opposite ways. The judge misses about
  10% of real defects (its sensitivity is about 90%), which pushes the share
  down. It may also call some non-defects defects, which pushes the share up,
  and how often it does so (its specificity) is unmeasured. The share is neither a lower nor
  an upper bound.
- Calibration measures the judge's sensitivity only. No disposition measures
  its specificity (how often it calls a non-defect a defect): `wont-fix` mixes
  valid-but-deferred findings with rejected ones. The only adjudicated
  negatives in the repository are the 56 items of
  `tests/fixtures/refuter-agreement/corpus.jsonl`; measuring specificity on
  them is a follow-up.
- The judge shares a provider with the refuter, and for some items its model.
- The Wilson interval treats items as independent and ignores clustering
  within reviews; the distinct-review count shows how clustered each sample
  is.
- The judge reads the artifact at the reviewed revision; it cannot see what the
  reviewer knew beyond it.
