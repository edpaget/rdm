# Refuter quality is measured by replaying recorded findings

| | |
|---|---|
| **Decided** | 2026-12-10 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/bench/refuter-precision-corpus.md` |
|  | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/bench/refuter-precision.md` |
|  | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/bench/refuter-replay.md` |
|  | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/bench/refuter-effort.md` |

## Decision

A refuter is the agent that tries to prove a review finding wrong. To compare two settings of it, `rdm-measure` gives findings from past reviews to both, and scores each pair of verdicts.

- **A stronger model labels the findings nobody ever judged,** and how far it can be trusted is measured and reported with every result.
- **What is mined, labelled or replayed is never committed.** It quotes the code and plans of other projects. A report carries totals only.
- **A report changes no default.** It states an effect, its uncertainty and its cost. The operator decides.

[Benchmarking the refuter](../guides/refuter-benchmark.md) says how to run it.

## Why

**Replaying is needed because a rejected finding disappears.** No person ever sees it, so past reviews alone cannot say how often a real defect was thrown away. Running both settings on the same findings also shows a smaller difference than two separate samples would.

**The judge is measured because it is a model too.** Findings that a person went on to fix are real, so the judge should call them real. It did for 90.8% of them in code reviews and 88.2% in plan reviews. How often it calls a wrong finding real is not known, and it comes from the same provider as the refuter, so it may share its blind spots.

**Findings from many projects are used** because this one's are unusual: its refuters reject about 1% of findings in code reviews, against 8 to 15% elsewhere.

**The report does not decide** because a sample is seldom large enough. The first comparison, of high and extra-high effort on 301 findings, showed a clear difference in tokens. Every difference in quality was too small for that sample to detect. The report says "could not tell", which is not "no difference".

## Rejected

- **Taking the past verdict as the truth.** The refuter would be graded by itself.
- **Leaving failed judgments in as "not a defect".** They stay unlabelled and are counted.
- **A public benchmark.** The one examined, SlopCodeBench, carries no review findings. It is used for [another question](../guides/scbench-benchmark.md).

## What would reopen this

None was recorded. The decision rests on past reviews being the only large source of real findings.
