# Run costs

`rdm cost` counts the tokens that a session of Claude Code used, by model and by agent. It reads the files in which Claude Code records a session, sends nothing anywhere, and knows no prices. It does not need a plan repo.

```console
$ rdm cost --session 11111111-2222-4333-8444-555555555555
# Session 11111111-2222-4333-8444-555555555555 (project example)

Scope: whole session

## Tokens by model

model          requests  input  output  cache_write_5m  cache_write_1h  cache_read  total
claude-opus-4  2         150    50      200             0               2200        2600
total          2         150    50      200             0               2200        2600

## Sources

kind  id                                    label         anchor                flags  requests  total
main  11111111-2222-4333-8444-555555555555  main session  2026-01-05T10:00:00Z  -      2         2600
```

| Call | Counts |
|---|---|
| `rdm cost --session <id>` | That session |
| `rdm cost --workflow-run <run>` | One workflow run, in whichever session it was. The `wf_` before its id may be left out |
| `rdm cost` | The session in `CLAUDE_CODE_SESSION_ID`, which Claude Code sets for its own commands |

What a roadmap cost is [a report of its own](roadmap-costs.md). A session of Codex is not counted. Of one of pi, that report counts what Claude Code used behind it.

## What is counted

Each request to a model is counted once, in five classes:

| Class | Tokens |
|---|---|
| `input` | Input that was not in the cache |
| `output` | What the model wrote |
| `cache_write_5m`, `cache_write_1h` | Input written to the cache, for five minutes or for an hour |
| `cache_read` | Input read from the cache |

A request can stand in a file several times, since it is written while the answer comes in. The last line counts. When two files have the same request, it is counted in the first of them: the main session comes first, then the agents, then the workflow runs.

Not counted are:

- a line without a request id;
- a request with 0 in all classes, which is a missing measurement and not a small one;
- the totals that Claude Code records beside a workflow run. They [leave out most of the tokens](../../decisions/token-cost-basis.md), and are printed as `sidecar totalTokens` for comparison alone.

## Sources

| `kind` | Is |
|---|---|
| `main` | The session itself |
| `agent` | An agent started with the `Agent` tool, also by another agent |
| `workflow_agent` | An agent started by a workflow script |

`anchor` is the moment in the main session at which the agent was started, or its workflow returned. An agent that another one started has the anchor of that one. `unanchored` stands there when the main session does not mention any of them. Their tokens are counted all the same.

`flags` says more about some of them:

| Flag | Meaning |
|---|---|
| `errored` | The agent ended in an error. What it used until then is counted |
| `cached` | A resumed workflow took over its earlier answer, at no cost |
| `<n> dup dropped` | So many of its requests were counted in another source |

rdm looks for the files in `projects/` of the directory in `CLAUDE_CONFIG_DIR`, or else of `~/.claude`. It looks through every project there, because a session in a git worktree is kept under another name than one in the repository.

## Output

`--format json` has all of it, with the tokens by model for each source too. `markdown` has the tables above, and `table` puts the fields of the JSON in one table and cuts off long ones.

With `--workflow-run` everything is about that run alone.

## Warnings

What could not be read is left out, and a line under `## Warnings` says what, or an entry of `warnings` in JSON. Both are on standard output, and the exit status is 0. Warnings tell, for example:

- a file of a workflow run is no JSON;
- the transcript of a workflow agent is missing, so that it counts as zero;
- a session is in two projects, and one of them was used;
- requests were left out because they are counted elsewhere, or have no measurement;
- an agent that a workflow agent started would not be found. That one is there for every session with a workflow run.

A line without a request id is left out without a warning. Claude Code does not document its files and can change them, so a count that looks too small may have that cause.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `no session to report …` | Neither option is given, and `CLAUDE_CODE_SESSION_ID` is not set | 1 |
| `session <id> was not found …` | No project has it. The message lists where rdm looked | 1 |
| `Workflow run <run> was not found in any session …` | The same for a workflow run | 1 |
| `Workflow run <run> has a sidecar in session <id>, but it could not be read as a run …` | Its file is damaged | 1 |
| `invalid id "<text>" …` | The id has a path separator, for example | 1 |
| `cannot find Claude Code's data directory …` | Neither `CLAUDE_CONFIG_DIR` nor `HOME` is set | 1 |
| `the argument '--session <UUID>' cannot be used with '--workflow-run <WF_ID>'` | Both are given | 2 |
