# Codex runs

Each run of the [Codex runtime](codex-runtime.md) leaves a directory, the `runDir` of its specification. It shows what was judged and what was written to the plan repo, also when the run was cut off.

## Files

| File | Holds |
|---|---|
| `manifest.json` | The checkout with its branch and commit, the plan repo with its commit, the binary, the project, the sessions, the process, the [state](#states) and `uncertainWrites` |
| `journal.jsonl` | One entry per line, in order, each with `type`, `at` and `data`: every rdm command and what it printed, every agent with its model and the tokens Codex reported, and what was under review |
| `call-<n>/` | What the agent `<n>` wrote: its events, and its errors |
| `result.json` | What was printed at the end, or `error` and `uncertainWrites` when the run failed |

Only the user can read them. They can contain source and plan text, so they do not belong in a repository. What looks like a key or a token is blacked out in the output of agents, and nowhere else.

A run writes in a [session](../plan-data/sessions.md) of its own, `codex-` and a random part. It is `session` in the manifest, and the caller's is `parentSession`. So what the caller has staged is never committed with it.

## States

| `status` | Meaning |
|---|---|
| `running` | It is at work, or was killed |
| `completed` | It has a result. That does not mean approval: look at `outcome` |
| `failed` | It ended with an error. The files stay |

A specification that is refused outright, such as one with an unknown `operation`, leaves no directory.

`uncertainWrites` is `true` when a command that writes failed, or when the estimates that were read back are not those that were written. The runtime then writes nothing more. It never repeats a write, and never continues a run.

## Recovery

A run that only reviewed has changed nothing, and can be started again with a new `runDir`. So can a preview.

After an estimate with `"apply": true` that is `failed` or still `running`, look at what was written first:

1. **Make sure that it has ended.** `runner` in the manifest has the process id and the name of the computer. An id can be in use again, so compare the command and the start too. `kill -TERM <pid>` stops a run with its agents. A run that was killed with `kill -9` can leave agents behind, which go on until they are done.
2. **Compare the journal with the plan repo.** A `write-intent` is a write that began. It is followed by `write-acknowledged`, by `write-uncertain`, or, if the run was cut off, by nothing. `rdm phase show` says what is there. A commit can have worked though its answer was lost, so look at the history too.
3. **Finish or undo it in the session of the run.** With `RDM_SESSION` set to the session in the manifest, `rdm status` lists what is staged and `rdm commit` commits just that.
4. **Start again** with a new `runDir`. Phases that have a rating by now are skipped.
