# Fitting the estimator's formula

An estimate can come from a small model on your own machine. The model gives an item five scores from 1 to 5: ambiguity, subtlety, verification, coupling and size. A formula turns the first four into a difficulty. `rdm-measure fit-estimator` finds its weights from finished phases and tasks: which scores went with rework in review.

The fit spends nothing. Its result is a coefficients file and a report. No command of `rdm` reads the file. [Judging a formula](judge-a-formula.md) says how it is decided whether one is better than the estimator in use.

## What you need

- **Finished work that was reviewed.** For planning and for implementation apart, at least 30 items with rework and 30 without. A project counts only where it has both in the same era.
- **[Ollama](https://ollama.com) 0.40.4 or later,** and a model that writes text (`completion` in `ollama show`) or decides (`decision`).
- **A labels file,** which maps the name of each project to the label that every output uses. A project without a label is not read, so leave out one that must not be used. `rdm` needs none. Where two plan repos have a project of the same name, write `<repo>/<project>`:

  ```json
  { "orchard": "A", "north/harbour": "B", "south/harbour": "C" }
  ```

`--plan-repo` mines a plan repo with the default [eras](../estimator-history-eval.md#eras). One that needs its own, or exclusions or a dispatch index, is mined first, and the file is passed as `--corpus`:

```bash
target/debug/rdm-measure mine-estimate-corpus --root <plan repo> --project orchard \
  --tier-era-start <time> --effort-era-start <time> --exclusions <file> --out orchard.jsonl
```

`--scores` takes scores made elsewhere, for example [with a hosted model](judge-a-formula.md#3-fit-the-reference). It works with corpora only, because the text of a plan repo goes to nobody but the model on your machine.

## Starting the server

Start a second server beside your own, which keeps its settings:

```bash
OLLAMA_HOST=127.0.0.1:11500 OLLAMA_NO_CLOUD=1 OLLAMA_NOPRUNE=1 \
OLLAMA_KV_CACHE_TYPE=q8_0 OLLAMA_FLASH_ATTENTION=1 \
LLAMA_ARG_CACHE_RAM=0 OLLAMA_KV_CACHE_DISK_SIZE=0 ollama serve
```

`LLAMA_ARG_CACHE_RAM=0` keeps the memory small, and `OLLAMA_KV_CACHE_DISK_SIZE=0` keeps text derived from your plans off the disk.

A decision model takes its context from its own parameters, and a request cannot lower it. `kev:9b` asks for so much that it needs up to 12 GB. Make a smaller one once; it downloads nothing more than the model:

```bash
export OLLAMA_HOST=127.0.0.1:11500
ollama pull kev:9b-q4_K_M
printf 'FROM kev:9b-q4_K_M\nPARAMETER num_ctx 16384\n' > kev-9b-16k.modelfile
ollama create kev-9b-16k -f kev-9b-16k.modelfile
```

## Running the fit

```bash
cargo build -p rdm-devtools
target/debug/rdm-measure fit-estimator \
  --plan-repo north=<plan repo> --plan-repo south=<plan repo> --projects labels.json \
  --scorer http://127.0.0.1:11500 --scorer-model kev-9b-16k \
  --cache scores.jsonl --out coefficients.json --report report.md
```

- **Only this machine is asked.** An address that is not a loopback one is refused before a plan is read. A model that runs remotely, by its name or by what the server says of it, is refused before any text is sent. A server that forwards text and does not say so goes unnoticed, so use one that you started.
- **The items are counted first.** With too few of them nothing is scored.
- **Each score is appended to the cache at once.** The same command goes on after an interruption, and a later one scores only items that are new or changed. The cache holds no text and no item's name. It is what makes a fit repeatable: a model that is asked again may answer differently.
- **The model is unloaded after the run,** also after one that failed. The run does not start while the server has another model loaded.
- **Eight failed calls in a row stop it** with exit code 3.
- **A long text is cut** to 45,000 characters. `--max-input-chars` sets a lower limit for a model that needs too much memory.

Projects that [the study of the estimator](../estimator-history-eval.md#project-groups) holds out or leaves out are never fitted or sent. Of every other project the held-out quarter of the items is not fitted on either. With `--compare-recorded`, the report compares the formula with the difficulty that those items carried, for projects the study does not have.

Exit code 1 without a new coefficients file means that no target could be fitted. The report says why. A file that an earlier fit left at `--out` stays as it was, and the message says so.

## Reading the report

It names projects by label, and no items. For each target:

| Part | What to look at |
|---|---|
| Strata | The items of each project and era. One where all or none were reworked is left out |
| Scores | How they spread. A score that is nearly always the same tells nothing. Also the texts that were shortened, the items without scores, the seconds an item and the peak memory |
| Weights | Ambiguity, subtlety and coupling can only raise the difficulty, and verification only lower it. A weight of 0 means that the score did not help |
| Effort | What more effort took away from the rework. At 0, nothing was corrected for it |
| Strength | The strongest regularisation within one standard error of the best. If it is the strongest of all, the scores say little |
| Levels | Where each level begins. The shares aimed at are 10% `trivial`, 20% `easy`, 35% `moderate` and 35% `hard` |
| Items that were held back | How often the formula ranks an item with rework above one without: 0.5 is chance. Read the interval first |

The peak memory is measured on macOS only. Elsewhere, `--memory-cmd` takes a shell command that prints the bytes. A measurement that takes more than 30 seconds is given up, and [the score has no peak](judge-a-formula.md#when-a-measurement-is-missing).
