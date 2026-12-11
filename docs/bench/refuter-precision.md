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

> **Pending.** The labelling run has not been made yet. Its spend is the
> operator's call: a short pilot first, to measure the per-call tokens, then
> the chosen fractions. The output of `--report` on that run's labels file goes
> here, with the run's flags.

## Limits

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
