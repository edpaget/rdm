# Slow checks stay out of the commit hook

| | |
|---|---|
| **Decided** | 2026-08-30 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/verify-gate.md` |

## Decision

The commit hook of this repository runs only checks that are quick enough for each commit. The slow ones run once for each phase, as the [verify command](../specs/review/verify-gate.md), and again at [landing](../specs/review/landing.md).

## Why

- **A slow hook gets bypassed.** A hook that takes minutes invites `--no-verify`, and then it checks nothing.
- **At landing alone, failures come late.** Phases had passed their code review, with each commit through the hook, and their tests failed when they were to land.
- **Landing cannot do without its own run.** Only then is the work on the main branch as it is now.

The price is that a commit within a branch can break a slow test, which shows only when the phase is verified, or lands.

## Rejected

**Moving the whole test suite into the hook.**

## What would reopen this

None was recorded.
