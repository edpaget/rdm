# Token cost is counted from transcripts

| | |
|---|---|
| **Decided** | 2026-07-26 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/token-baseline.md` |

## Decision

What a run costs in tokens is counted from the transcripts of its agents:

- each request once, by its request id, taking the last line written for it;
- in four classes: output, uncached input, cache writes and cache reads.

The totals that Claude Code records beside a workflow run are never used as the cost. [Run costs](../specs/lane/run-costs.md#what-is-counted) describes how `rdm cost` counts.

## Why

The recorded totals leave out cache reads, which were 91% of all tokens. Over 40 runs they said 110.8 million where the transcripts held 1,205.6 million, 10.9 times as many.

This changes conclusions and not only totals. By the recorded totals, reviewing cost 11.1 times as much as implementing. Counted from transcripts it was 1.67 times. An implementing agent takes many turns, and each one reads the whole conversation so far from the cache.

An agent also costs something before it does any work: a median of 38,838 tokens, measured on its first request.

**Comparing two measurements.** Compare the same kind of agent, or the cost of one call. The total of a run says little, since runs differ in how many agents they start.

## The first measurement is kept as it was

[`token-baseline.json`](../token-baseline.json) holds the figures of July 2026 and of the comparisons that followed. It is a record, and is not brought up to date: a baseline that moves cannot be compared with. Some commands in it name scripts that no longer exist. They say how a figure was made, and are not instructions.

## Rejected

- **The recorded totals,** for the reasons above.
- **Estimating the start-up cost by fitting a line through tokens and tool calls.** Cache reads grow with every turn, so the line does not meet the axis at the start-up cost. The first request shows it directly.

## What would reopen this

None was recorded. The decision rests on transcripts holding the usage of each request, and on the recorded totals leaving out cache reads.
