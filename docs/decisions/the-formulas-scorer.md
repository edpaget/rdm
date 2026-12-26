# The formula's local scorer is `kev-9b-16k`

| | |
|---|---|
| **Decided** | 2026-12-25 |

## Decision

A formula rates difficulty from five scores that a model gives a text. Two such formulas are judged on the [held-out set](../estimator-history-eval.md#the-held-out-set-and-its-ledger):

- **`formula-local`** has the scores of `kev-9b-16k`, a decision model on the user's machine. It may replace the estimator in use.
- **`formula-claude`** has the scores of `claude-opus-5-6`. It is a reference, and never replaces it.

Both are frozen as `formula-local.json` and `formula-claude.json` in [`tests/fixtures/estimate-history/`](../../tests/fixtures/estimate-history/). The choice and its reasons were recorded before any held-out item was scored.

## Why

The [rule](../guides/judge-a-formula.md#2-fit-on-dev-and-choose) was fixed before the first figure: of the models whose mean AUC is within 0.02 of the highest, the one with the smallest peak memory. The AUCs are out of fold and combined, on 442 planning items (71 with rework) and 440 implementation items (104 with rework).

| Scorer | Planning | Implementation | Mean | Peak memory, GB | Seconds: planning, implementation |
|---|---|---|---|---|---|
| `ministral-3:8b` | 0.5769 | 0.6202 | 0.5986 | 7.781 | 1.6, 7.0 |
| **`kev-9b-16k`** | 0.5338 | 0.6395 | 0.5867 | 7.648 | 1.1, 5.6 |
| `gemma4:e4b-it-qat` | 0.5235 | 0.6210 | 0.5723 | 7.063 | 0.9, 2.5 |
| `pplx-decider-flash:4b-nvfp4` | 0.5332 | 0.5782 | 0.5557 | 7.643 | 0.4, 0.9 |
| `granite4.2:8b` | 0.4821 | 0.6159 | 0.5490 | 7.194 | 1.5, 7.5 |
| `qwen3.5:4b` | 0.4682 | 0.5683 | 0.5183 | 7.833 | 1.8, 4.2 |
| Reference: `claude-opus-5-6` | 0.6144 | 0.6838 | 0.6491 | - | 1.8, 1.9 |
| Estimator in use | 0.5956 | 0.6229 | 0.6093 | - | - |

`kev-9b-16k` is 0.0119 below the highest mean, and `gemma4`, the next, 0.0263. `kev-9b-16k` needs 0.13 GB less than `ministral-3`. `pplx-decider-flash` read at most 5,625 characters, because it needs more than 8 GB for longer texts. The others read 45,000.

The differences from the estimator in use, on the same items:

| Scorer | Planning | Implementation |
|---|---|---|
| `ministral-3:8b` | -0.0187 [-0.0908, 0.0566] | -0.0026 [-0.0682, 0.0624] |
| **`kev-9b-16k`** | -0.0618 [-0.1493, 0.0317] | 0.0166 [-0.0692, 0.1074] |
| `gemma4:e4b-it-qat` | -0.0721 [-0.1457, 0.0030] | -0.0018 [-0.0892, 0.0889] |
| `pplx-decider-flash:4b-nvfp4` | -0.0624 [-0.1479, 0.0236] | -0.0447 [-0.1065, 0.0200] |
| `granite4.2:8b` | -0.1135 [-0.1917, -0.0292] | -0.0070 [-0.0735, 0.0612] |
| `qwen3.5:4b` | -0.1274 [-0.2084, -0.0419] | -0.0545 [-0.1276, 0.0154] |
| Reference: `claude-opus-5-6` | 0.0188 [-0.0428, 0.0796] | 0.0609 [0.0002, 0.1228] |

**No local model was shown to be better on dev.** The formula is judged all the same: to leave out a poor result would hide it.

**The reference's gain for the implementation is fragile.** Its interval begins at 0.0002, and the difference is smaller than the minimum detectable one, 0.0875. Project A carries it, with 0.0806 [0.0108, 0.1504]. In `rdm` it is 0.0045 in the newer stratum and -0.2083 in the older one.

## What the fits show

- **The strength of the regularisation was hardly chosen by the data.** The rule takes the largest strength within one standard error of the best. That error, 0.018 to 0.030, is larger than most differences between strengths. So 13 of the 14 fits took the largest, 3, and the reference's for the implementation took 1. The weights are small, and close to the association of each score with rework on its own.
- **The correction for effort is 0 in every fit.** On dev, more effort did not go with less rework.
- **`kev-9b-16k` tells descriptions apart poorly.** Its planning interval, 0.4668 to 0.5978, includes 0.5, and its coupling score rounds to 3 for 406 of 442 items.
- **Its weakest stratum is `rdm/tier` for the implementation:** 0.3917 [0.2188, 0.5417], on 27 items.
- **`qwen3.5:4b` gave no signal for planning.** Every weight is 0, and every item is `moderate`.
- **The two sides are not alike.** The estimator in use was asked three times by `claude-opus-5-6`, and each scorer once.
- **The figures are a little too good.** The best of six models was taken, and the strength was chosen on all folds.

## Limits of the measurement

- **The memory margins are thin.** `kev-9b-16k` stays 4.4% under 8,000,000,000 bytes, and the peak of another model was 0.6 GB higher on all of dev than on its longest texts. A higher peak on the held-out set stops the run there.
- **The search for names found one word.** The wording was searched for 8,517 names of projects, crates, items and files. "planned" is the name of a file in this repository and an ordinary English word. Ordinary words are accepted, and names of projects or crates never are, so it was judged a false positive. The rule's own list of word endings had missed it. Between 12 and 17 other ordinary words were found in each form of the questions, and nothing else.
- **The reference cost $35.09 on dev,** for 882 calls without a failure.

## How they are judged

The [guide](../guides/judge-a-formula.md#5-score-the-held-out-set) has the steps. Each candidate is scored three times on every item and judged once, `formula-claude` first and `formula-local` after it. Both read at most 45,000 characters. The local model runs on a server with the guide's settings. The reference is asked with this command, to the letter:

```text
claude -p --model opus --effort low --output-format json --tools "" --safe-mode --no-session-persistence
```

Nothing in either file, the wording or the settings changes before both are judged, whatever the first result is.

## What came of it

Neither target adopts `formula-local`, and the reference was not shown to be better than the estimator in use either. [The decision on the formula](../estimator-history-eval.md#the-decision-on-the-formula) has the conditions and the figures. The lines of both candidates are in [`holdout-ledger.jsonl`](../../tests/fixtures/estimate-history/holdout-ledger.jsonl), `formula-claude` first. The reference cost [$64.95](../estimator-history-eval.md#what-the-formulas-cost) in all. The choice of the scorer, above, is as it was before the held-out run.

## Rejected

- **To take the model with the highest mean.** Six models with so few items with rework differ by chance. Within 0.02, the memory of a laptop counts for more.
- **To choose again with a finer rule for the strength.** It would have been made for figures that were already known.
- **To let the reference replace the estimator in use.** The formula is there to rate without a hosted model. The reference shows how much accuracy the small model costs.

## What would reopen this

A formula with another scorer, another wording or another way to choose the strength. It is a [new candidate](../guides/judge-a-formula.md#judging-another-formula).
