# One run drives one roadmap

| | |
|---|---|
| **Decided** | 2026-06-29 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/autonomous-loop.md` |

## Decision

`rdm-autopilot` works on the roadmap it was given and no other. When that one is finished or blocked it stops, though another could be worked on. [Autopilot](../specs/lane/autopilot.md#the-loop) describes the loop.

## Why

- **Which roadmap comes next is a matter of priorities.** Those are a person's. Nothing in the plan repo says which of two roadmaps matters more.
- **A run stays something that a person can oversee.** It has one branch, one summary, and one place to look when it stopped.

## Rejected

**Going on to the next roadmap by itself.** It would keep an unattended run busy, with work that nobody had chosen.

## What would reopen this

None was recorded. An order of roadmaps that people keep in the plan repo would take away the first reason.
