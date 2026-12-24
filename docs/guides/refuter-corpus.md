# Comparing refuter models on checked findings

`tests/fixtures/refuter-agreement/corpus.jsonl` holds 56 findings: 44 from this repository's own reviews, and 12 written to fill gaps. A person decided for each whether it is a real defect. `rdm-measure refuter-agreement` gives them to refuters on different models and scores the answers. The set is small and its truth is good. [Benchmarking the refuter](refuter-benchmark.md) uses a large set whose truth comes mostly from a model.

The result so far is in [Refuters stay on the strongest model](../decisions/refuters-stay-on-the-strongest-model.md).

## 1. Compare models

**A run is one paid call for each finding, model and replicate.** Look at the plan first:

```bash
cargo build --workspace
target/debug/rdm-measure refuter-agreement --tiers opus,sonnet --replicates 2 --dry-run
target/debug/rdm-measure refuter-agreement --tiers opus,sonnet --replicates 2 \
  --concurrency 8 --out tests/fixtures/refuter-agreement/results-<label>.json
```

The first model is the baseline. `--only` and `--limit` take a part of the findings. To score a saved run again without a call:

```bash
target/debug/rdm-measure refuter-agreement \
  --score-only tests/fixtures/refuter-agreement/results-<label>.json
```

### Reading the score

- **Read the two errors apart.** A false negative is a real defect rejected, which ships. A false positive is a wrong finding kept, which costs a round of rework. They are never averaged.
- **Decide on the `authoritative` rates.** They leave out the findings on which reasonable reviewers could disagree.
- **Quote rates by class.** The set holds far more findings that are true but no defect than real reviews do, so its totals say nothing about reviews in general.
- **An answer without a verdict is `ungraded`** and counts for neither side.
- **Say that the prompt is the recorded one.** It asks about one finding at a time, and reviews now ask about several.

Write down the rule for deciding before the run, not after it.

## 2. Add findings

1. **Mine candidates.** Without `--corpus precision`, the miner takes this repository's own transcripts:

   ```bash
   target/debug/rdm-measure mine-refuter-corpus \
     --exclude-corpus tests/fixtures/refuter-agreement/corpus.jsonl \
     --out <candidates file>
   ```

   It never fills in `groundTruth`. A past verdict is not the truth, because a refuter gave it.
2. **Check each by hand.** Read the place the finding cites, in one commit that you use for all of them, and fill in `groundTruth`:

   | Field | Value |
   |---|---|
   | `defect` | Whether it is a real defect in that commit. One that has been fixed since is `false` |
   | `class` | `real-defect`, `mechanically-true-not-a-defect`, `false-premise`, `stale-fact`, `misread-scope` or `style-preference` |
   | `authority` | `authoritative` when something citable settles it, else `judgement-call` |
   | `evidence` | What settles it. An `authoritative` one must name a file, a commit or the like |
   | `adjudicatedAgainstCommit` | The commit you read |

3. **Add the lines to the corpus** and run its tests:

   ```bash
   cargo nextest run -p rdm-devtools --test measure_refuter_agreement
   ```

   They refuse an unknown field, a repeated id, and a set in which one class or source is too rare. They also refuse a changed prompt, so do not edit the prompt recorded in `rdm-devtools`: the past verdicts are about that text.

To see whether the set can answer what [sharing a refuter](../decisions/refuter-calls-are-shared.md) does to its verdicts, count the groups. This makes no call:

```bash
target/debug/rdm-measure refuter-agreement --batch-power
```

It prints `POWER: SUFFICIENT` once there are enough.

## 3. Check the recorded figures

[`token-baseline.json`](../token-baseline.json) holds the figures of past comparisons. This checks their arithmetic without the corpus and without a call:

```bash
target/debug/rdm-measure refuter-agreement --audit docs/token-baseline.json
target/debug/rdm-measure refuter-agreement --audit docs/token-baseline.json \
  --audit-section refuterBatching
```
