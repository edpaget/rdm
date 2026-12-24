# One refuter checks several findings, with a verdict for each

| | |
|---|---|
| **Decided** | 2026-12-23 for code reviews, 2026-12-24 for plan reviews |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/refuter-batching.md` |

## Decision

A refuter is the agent that tries to prove a finding wrong. It is given several findings at once, and returns a verdict for each. A failed call affects only the findings it held. [The verdicts](../workflow-schemas.md#the-verdicts) says how findings are grouped.

## Why

A defect in code is now checked by running it, in a worktree made for the review. A single review had produced sixteen findings, most about the same few files. One agent and one checkout for each paid the same start-up cost sixteen times.

The grouping follows what is needed to check the findings, such as the file they are about, and not which reviewer raised them. Findings are never merged by it.

**What is not known.** A refuter that rejects its first finding may be readier to reject the next. Whether this happens is unmeasured. The comparison that was prepared needed at least 6 groups of three or more findings, 18 findings in all. The labelled findings held 1 group of 3, so no run was made. It was designed for groups by reviewer, which is not the grouping in use.

## Rejected

**One refuter for each finding.** This was the earlier design. Every call paid about 38,800 tokens of context before it began, and a refuter could not see that two findings were the same.

## What would reopen this

Evidence that verdicts depend on the order or the company of the findings. The prepared comparison would show it. It needs 8 more labelled findings, and [`token-baseline.json`](../token-baseline.json) holds its target and decision rule under `refuterBatching`. Shared refuters lose if any of these holds:

- they reject more than one real defect more than single ones do, or their rate of doing so is over 10 points higher;
- groups with the same verdict throughout are over 25 points more common, or rejections rise with the position in the group;
- they do not use materially fewer tokens.
