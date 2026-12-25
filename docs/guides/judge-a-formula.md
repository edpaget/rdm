# Judging a formula

[Fitting](refit-estimator.md) gives a formula and figures on the items it was fitted on. Whether it rates better than the estimator in use is decided on the [held-out set](../estimator-history-eval.md#the-held-out-set-and-its-ledger), once for each candidate. These steps choose a scorer among several local models, judge the formula over its scores, and judge one over a hosted model's scores as a reference.

The rules here are fixed before the first score exists. None is changed for a result.

```bash
cargo build --release -p rdm-devtools
M=target/release/rdm-measure
STUDY="--corpus $HOME/rdm-bench/estimator/corpus.jsonl
  --corpus $HOME/rdm-bench/estimator/corpus-other-projects.jsonl
  --projects $HOME/rdm-bench/estimator/study/projects.json"
F=$HOME/rdm-bench/estimator/study/formula
LOCAL="--scorer http://127.0.0.1:11500 --scorer-model <model> --max-input-chars <limit>"
```

`$F` names items and stays outside the repository. Nobody opens a file or log of the held-out set there.

## 1. Try each model

[Start the server](refit-estimator.md#starting-the-server), always with the same environment. The scores file does not record it, so a server started otherwise would mix its answers in unnoticed. Score the ten longest texts of each target:

```bash
$M estimate-eval scores $STUDY --split dev --longest 10 $LOCAL --cache $F/<model>.jsonl
```

- **The limit** is the largest of 45,000, 22,500, 11,250 and 5,625 characters at which the peak memory is at most 8,000,000,000 bytes. Without one the model is out.
- **A model goes on** when all 20 texts have scores after at most three runs, and when all of dev would take less than three hours by `--dry-run`.
- **Nobody looks at an outcome** here.

## 2. Fit on dev and choose

```bash
$M fit-estimator $STUDY $LOCAL --cache $F/<model>.jsonl --out $F/<model>.json \
  --report $F/<model>.md --out-of-fold $F/<model>-ratings.jsonl
$M estimate-eval score $STUDY --ratings $F/<model>-ratings.jsonl \
  --baseline $HOME/rdm-bench/estimator/study/baseline-dev-ratings.jsonl --format markdown
```

- **A model is out** when its peak passes the limit after all, or when any item of either target has no scores after three runs. The held-out set is scored only when it is complete, and a model that fails on an item would fail on it again.
- **Each score needs its [peak](#when-a-measurement-is-missing).**
- **The figure of a model** is the mean over both targets of the combined AUC that `score` gives.
- **The choice:** of the models within 0.02 of the highest figure, the one with the smallest peak memory. One model serves both targets.
- **Nothing is revised.** The wording, the limits, the settings and the shares of the levels (cuts at 10%, 30% and 65% of the fitted items) stay as they are after the first run on all of dev.

The best of several models looks better than it is, so the record says how many there were.

## 3. Fit the reference

It gets the same wording and the limit of the chosen model. **Each call is paid.** Try ten calls, look at the projection, then do the rest:

```bash
export DISABLE_PROMPT_CACHING=1
HOSTED='claude -p --model opus --effort low --output-format json --tools "" --safe-mode --no-session-persistence'
$M estimate-eval scores $STUDY --split dev --max-input-chars <limit> \
  --scorer-cmd "$HOSTED" --cache $F/claude.jsonl --max-calls 10
$M estimate-eval scores … --dry-run
$M fit-estimator $STUDY --scores $F/claude.jsonl --out $F/claude.json --report $F/claude.md
```

The command and the limit are part of the scorer's definition, so both stay the same to the letter, on the held-out set too. That is why the variable is set beside the command. It saves money where each text is sent once; unset it before the repeats of step 5.

## 4. Freeze

One commit has both coefficients files, in `tests/fixtures/estimate-history/`, and the record of the dev results. No code changes between step 1 and this commit: the limit is an argument, and the coefficients carry it. Nothing changes after it. A formula that does not beat the baseline on dev is judged all the same.

Both names must be in `holdout-candidates.json`: the reference with the role `reference`, the other with `decide`.

## 5. Score the held-out set

From that commit, with a clean tree, for each candidate:

```bash
$M estimate-eval scores $STUDY --split heldout --repeats 3 <scorer> --cache $F/<name>-heldout.jsonl 2> $F/<name>-heldout.log
$M estimate-eval apply-formula $STUDY --split heldout --coefficients <file> \
  --scores $F/<name>-heldout.jsonl --out $F/<name>-heldout-ratings.jsonl
```

`apply-formula` prints how many ratings are missing and the peak memory, which say nothing of the outcome. **Above 8,000,000,000 bytes, or without a measurement, stop here.** An entry cannot be taken back, so the operator decides. The same holds when an item has no scores after three runs. No rule is relaxed afterwards.

To complete missing ratings, run `estimate-eval scores` again and then `apply-formula`, also where a message names `estimate-eval rate`.

Then **the reference first**, and the other after it:

```bash
$M estimate-eval score $STUDY --holdout --candidate <name> \
  --ratings $F/<name>-heldout-ratings.jsonl \
  --baseline $HOME/rdm-bench/estimator/study/baseline-heldout-ratings.jsonl --format markdown
```

A candidate that is adopted becomes the baseline at once. The reference could then no longer be compared with the same ratings. If the reference cannot be scored, the other waits for the operator.

An `adopt` makes a formula the next baseline. Whether it also ships is the operator's decision.

**The baseline is not run again.** A run with today's `estimate.mjs` would be accepted as soon as a comment in that file changed, and would replace the baseline in place.

## When a measurement is missing

One failed reading of the memory leaves a score without its peak, and the ledger then has no peak for that target. A score that exists is not asked for again. So after each run of a local model, on dev and on the held-out set, count such lines:

```bash
grep '"peakMemoryBytes":null' $F/<file>.jsonl | grep -vc '"scores":null'
```

Keep a copy of the file, remove exactly those lines, and run the same command again. A line is removed for its missing measurement only, never because of a score.

## Checks made by hand

| When | Check | It passes when |
|---|---|---|
| Before step 1 | The names in `study/names.json` are searched for in the wording | None is found |
| Step 1, for each model | An invented text of 90,000 characters is sent with `curl` | It is refused, or its token count shows that it was read whole |
| Step 5, before `score` | The peak memory that `apply-formula` prints | It is at most 8,000,000,000 bytes |
| After a `keep` for planning | `estimate-eval prompts` on dev | Every `promptSha256` is that of the baseline |

## What a rating holds

A rating names the coefficients file by its hash, as `estimatorLibSha256`, and the scorer by its definition. The scores are found by the prompt as it was built first, also when the scorer took only a part of it. An implementation rating has the size, rounded to a whole number, which moves no difficulty.

## Judging another formula

A formula that is fitted again is another candidate. It needs a name of its own, and items that finished after the last held-out run: the others have judged a formula before.
