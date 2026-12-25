# Benchmarking the refuter

A refuter is the agent that tries to prove a review finding wrong. This guide compares two settings of it, such as two efforts, on findings from past reviews. [Refuter precision by replay](../decisions/refuter-precision-by-replay.md) says why it is done this way. The tools are subcommands of `rdm-measure`, which is part of this repository and not of rdm's releases. Each one's `--help` describes its flags.

**Commit none of the files made here.** The archive, the corpus, the labels and the replays quote the code and plans of other projects. A report that you commit holds totals only and names no other project.

## 1. Archive the transcripts

Claude Code deletes old transcripts, so copy them first. Run this when no workflow is running, from this checkout:

```bash
cargo build --workspace
slug() { printf '%s' "$1" | tr -c 'A-Za-z0-9' '-'; }
EXCLUDE="$(slug "$HOME/Projects/<private-project>")"
target/debug/rdm-measure archive-transcripts --to ~/rdm-transcript-archive \
  --exclude-project-slug "$EXCLUDE"
```

A project's slug is its directory with every character but ASCII letters and digits replaced by `-`. The flag matches the start of a slug, so it leaves out the project's worktrees too. It also leaves out every session with a run that was started elsewhere and whose recorded source is that project.

Run the command again whenever you like. It adds what is new and deletes nothing, so the archive keeps what Claude Code has dropped. It replaces an archived file only when the source has grown: it has to begin with exactly the archived bytes, and go on after them. So the transcripts of a session that was still running are brought up to date. The record of a workflow run that was still going (`wf_*.json`) is not, because Claude Code rewrites it.

A line on stderr counts what was done:

| Count | Holds |
|---|---|
| `sessionsNew`, `sessionsPresent` | Sessions that were not in the archive before, and those that were |
| `filesCopied` | New files |
| `filesUpdated` | Files replaced because the source had grown |
| `kept` | Files left as they were |
| `keptDiffering` | Those of them whose size is not that of the source |
| `excludedProjects`, `excludedSessions` | What `--exclude-project-slug` left out |
| `skippedSymlinks` | Symbolic links, which are not followed |

`--all-sessions` also archives the sessions without a workflow run, which the corpus does not need. Then `--exclude-project-slug` leaves out such a session too when its transcript shows that it worked in a directory of that project.

**Who can read the archive.** A transcript holds whatever its session read. On Unix only you can read what the command writes: a file gets the mode 0600, also when it is replaced, and a directory that the command creates gets 0700. Everything else keeps its mode. To close an archive that an older version or another program filled, run `chmod -R go-rwx ~/rdm-transcript-archive` once.

## 2. Mine the corpus

```bash
mkdir -p ~/rdm-bench
target/debug/rdm-measure mine-refuter-corpus --corpus precision \
  --root ~/rdm-transcript-archive --rdm-bin "$PWD/target/debug/rdm" \
  --exclude-project-slug "$EXCLUDE" \
  --fallback-project "$(slug "$HOME/Projects/<old-project>")=<rdm-project>" \
  --out ~/rdm-bench/refuter-precision.jsonl
head -1 ~/rdm-bench/refuter-precision.jsonl
```

These must exist:

- a plan repo, named by `RDM_ROOT`, that knows every mined project;
- the source checkout of every code review, or the main checkout of its worktree, with the reviewed commit in it;
- a `--fallback-project` for each project whose older runs did not record which rdm project they were for.

What is missing is skipped and counted, and does not stop the command.

**Reviews made since a refuter checks several findings in one call add no items.** The miner reads calls that held one finding, and skips the others as `bundled-verdicts`. So the replay measures the refuter as those older reviews asked it.

### Reading the header

The first line of the file is its header. In every group and in the totals, `items` plus all `skips` equals `refuteRecords`. `byDisposition` says what became of a finding. `unpersisted` means the review holds no comment that a person could act on for it.

| Skip reason | The record … |
|---|---|
| `no-project` | recorded no project and matched no `--fallback-project` |
| `unrecoverable-mode` | does not say whether it was a code or a plan review |
| `no-transcript`, `no-prompt` | has no transcript, or no prompt in it |
| `bundled-verdicts` | held several findings |
| `unparseable-finding`, `no-verdict` | has no finding, or no verdict, that can be read |
| `no-source-pin` | (code) does not name the commits reviewed |
| `review-unavailable` | has a review that rdm could not list or show |
| `no-review` | has no review in the plan repo |
| `no-repository`, `head-unavailable` | (code) has no checkout left, or its commit is gone |
| `no-excerpt-path`, `excerpt-unavailable`, `no-excerpt-anchor` | (code) names no file, one that is missing, or no place in it |
| `no-document-ref`, `no-review-commit`, `document-unavailable` | (plan) names no plan document, no commit of it, or one that cannot be shown |

## 3. Label

A stronger model judges the findings that no person did. **Every item is a paid call, so look at the plan first:**

```bash
target/debug/rdm-measure label-refuter-corpus \
  --corpus ~/rdm-bench/refuter-precision.jsonl \
  --fraction code:survived=0.6 --fraction plan:survived=0.25 \
  --calibration-size 200 --dry-run
```

Drop `--dry-run` to run it. After an interruption, or when some items stayed unlabelled, run it again with the same flags: it repeats only those. `--report <labels file>` prints how often the judge agreed with people.

Finish labelling before you replay. A new label moves an item to another class and changes the sample.

## 4. Replay

```bash
mkdir -p ~/rdm-bench/pinned && cp target/debug/rdm ~/rdm-bench/pinned/rdm
target/debug/rdm-measure replay-refuter-corpus \
  --corpus ~/rdm-bench/refuter-precision.jsonl \
  --arm claude-opus-5-5:high --arm claude-opus-5-5:xhigh \
  --fraction code:addressed=0.2 \
  --fraction plan:addressed=0.1 --fraction plan:refuted=0.5 \
  --fraction code:wont-fix=0 --fraction plan:wont-fix=0 \
  --fraction code:unlabelled=0 --fraction plan:unlabelled=0 \
  --rdm-bin ~/rdm-bench/pinned/rdm --max-items 300 --dry-run
```

- **Run in parts.** Replace `--dry-run` by `--max-calls <N>`. Start with about 120 calls, then replace it by `--report` and read the tokens for each call and the permission denials. Go on until the dry run shows `pending 0`. Finished calls are kept, and the report of any part is an honest smaller sample. After 8 failures in a row it stops with exit status 3, for example when the login has lapsed: fix that, and run the same command again.
- **Keep `--rdm-bin`, `--work-dir` and `--max-items` the same** for the run, the dry run and the report. The first two are part of every prompt, so a change throws away the calls already made: `superseded` in the dry run must stay 0. A larger `--max-items` extends the same sample.

## 5. Size the next comparison

This is what the comparison of high and extra-high effort on 301 items could detect, at 80% power and a two-sided 5% level. MDD is the smallest difference the sample could detect. The last column estimates the same from the bootstrap.

| Mode | Rate | n | n_eff | Discordance | MDD | Bootstrap-SE MDD |
|---|---|---|---|---|---|---|
| code | false-keep | 36 | 33.8 | 27.3% | 24.3 pts | 23.9 pts |
| code | false-drop | 125 | 95.1 | 1.2% | 3.2 pts | 1.8 pts |
| code | tokens per item | 161 | 114.3 | n/a | n/a | 45,616 tokens |
| plan | false-keep | 61 | 54.8 | 28.4% | 19.7 pts | 22.2 pts |
| plan | false-drop | 79 | 62.6 | 17.6% | 14.6 pts | 14.5 pts |
| plan | tokens per item | 140 | 94.4 | n/a | n/a | 32,801 tokens |

False-keep is the share of wrong findings the refuter kept. False-drop is the share of real defects it rejected. `n_eff` is the size after weighting. Discordance is how often the two settings disagreed.

**A difference inside its MDD, with an interval that includes 0, means "could not tell", not "no difference".** Code false-keep cannot be sharpened much: that corpus held at most 104 labelled wrong findings in code.

Tokens were the clear effect, as the mean per item:

| Mode | `high` | `xhigh` | Ratio |
|---|---|---|---|
| code | 177,178 | 509,026 | 2.87 |
| plan | 102,686 | 199,072 | 1.94 |

[Comparing models on checked findings](refuter-corpus.md) uses a smaller set of findings that a person labelled.
