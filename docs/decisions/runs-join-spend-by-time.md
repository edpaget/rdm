# Spend is joined to a run by time

| | |
|---|---|
| **Decided** | 2026-09-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/run-accounting.md` |

## Decision

What a phase cost is found by comparing times: when the phase began and ended, as the run recorded it, and when a request was made or an agent was started, as Claude Code recorded it. [Joining runs to spend](../specs/lane/roadmap-costs.md#joining-runs-to-spend) has the rules.

## Why

- **It is all that both records have.** Claude Code knows nothing of phases. The run knows the session, and does not know its requests or agents.
- **A phase is worked on alone.** The driver starts one, waits for it, and starts the next. So a moment belongs to one phase at most.
- **An agent counts whole,** where the main session started it. It need not be cut in pieces, and appears once in the report.

The requests of the main session are placed one by one instead. That session drives every phase, and as a whole it would fall to a single one. Those of an agent with a session of its own, such as one behind pi, are placed one by one too, because nothing records when it was started.

## Rejected

**Going by names,** such as the description an agent was started with. Nothing ensures that they name the phase.

## What would reopen this

Phases of one run that are worked on at the same time.
