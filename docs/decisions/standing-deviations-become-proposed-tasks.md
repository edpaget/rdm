# Old breaches of a standard become proposed tasks

| | |
|---|---|
| **Decided** | 2026-09-27 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/specs-and-standards.md` |

## Decision

Code that was there before a rule, or that slipped past it, may break it. Such a breach never holds up unrelated work and is never fixed automatically. It is proposed as a task, which a person accepts or declines.

Two ways to find them were chosen, and both are built.

- **While a file is being changed.** A reviewer who already has the rules for that file also reports old breaches in it, as advice. See [old violations](../specs/lane/old-violations.md).
- **By a periodic sweep.** It takes one rule and one module at a time, starting where the code changes most. Each finding quotes its rule and the code. A second agent confirms a broken rule by reading, and only a claim about behavior needs something that can be run. Findings with one cause are grouped, and one that was declined is not raised again. See [sweeps](../specs/lane/sweep.md).

A third way was put off: an agent writes a real check, such as a lint for a forbidden call, for a rule that a tool can decide. It would run with the project's other checks. What already breaks the rule would be fixed with it, or the check would start as advice.

A practice such as writing the test first leaves nothing to find afterwards, so it is only judged while the work is done.

## Why

| Evidence | What follows |
|---|---|
| At Facebook, about 70% of the Infer tool's findings were fixed when shown on a change, and almost none when the same findings came as a list (Distefano and others, 2019) | Changed files first |
| Developers ignore a tool when more than about 10% of what it says is wrong (Sadowski and others, 2015 and 2018) | Few, sure findings |
| 60 to 80% of raw findings by language models are wrong (SmellBench; Du and others, 2026), and models do not correct themselves without outside feedback (Huang and others, 2024) | A second agent checks each one |
| Narrow questions with a tool beat open ones (Liu and others, 2025; iSMELL, 2024) | One rule and one module at a time |
| Written rules can be turned into checks (Dicto, 2015; ContextCov, 2026) | The way that was put off |
| Limits for each rule, and lasting suppression, are what made Google's AutoCommenter useful (arXiv 2405.13565) | Declined findings stay away |
| Aggressive automatic refactoring makes code worse (SmellBench; RefactorBench, 2025) | Propose, do not apply |

How much a sweep of a whole repository by agents misses has hardly been measured.

## Rejected

- **Holding work back** for breaches it did not cause.
- **Fixing them automatically.**
- **One agent over the whole repository.**
- **A list of known breaches that may only shrink,** and scripts that search the source for text. Both check that something is still true instead of finding out what is wrong, which [`PRINCIPLE-14`](../standards/testing.md#principle-14--no-guards-verifying-something-else-is-still-true) rules out.

## What would reopen this

Checks written by agents are to be looked at again once it is known how often the proposed tasks are accepted.
