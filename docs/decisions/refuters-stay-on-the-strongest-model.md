# Refuters are not moved to a cheaper model

| | |
|---|---|
| **Decided** | 2026-07-29 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/refuter-model-tiering.md` |

## Decision

rdm's defaults keep the refuter, the agent that tries to prove a finding wrong, on the strongest model. [Model settings](../specs/lane/model-settings.md) says how to set another, and [the refuter's floor](../specs/lane/model-profiles.md#the-refuters-floor) how the refuter gets at least the tier of the agent it checks.

## Why

Refuters used about a fifth of the tokens of the autonomous lane, so a cheaper model was tried. The two errors a refuter can make do not cost the same:

- **It rejects a real defect.** The defect ships, and nobody sees that it was found.
- **It keeps a finding that is wrong.** Someone spends a round of rework on it, and notices.

So the rule, written down first, was that the cheaper model must reject no more real defects than the stronger one.

| | Opus | Sonnet |
|---|---|---|
| Rejected a real defect | 1 of 6 (17%) | 2 of 5 (40%) |
| Kept a wrong finding | 3 of 7 (43%) | 5 of 10 (50%) |
| The same, for facts that are true but no defect | 2 of 5 (40%) | 3 of 6 (50%) |
| Changed its verdict between two runs | 2 of 5 (40%) | 2 of 7 (29%) |
| Tokens for each run | 532,919 | 1,008,143 |

Sonnet was worse on the error that matters, and used 89% more tokens, because it read more to reach a verdict.

**The sample is small:** 8 findings, each run twice on both models, 32 calls, with the prompt of that time. It does not show how large the difference is. It gives no reason to change, and when a measurement cannot settle it, the safer model stays.

## Rejected

**Moving refuters to Sonnet.** Its tokens cost less each, but it used nearly twice as many.

## What would reopen this

A newer or different model. The labelled findings and the tool that replays them are kept, so [the comparison can be repeated](../guides/refuter-corpus.md).
