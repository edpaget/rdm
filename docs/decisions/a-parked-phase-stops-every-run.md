# A parked phase stops every run

| | |
|---|---|
| **Decided** | 2026-12-25 |
| **Original** | `git show 17ba9a77b22fde2c2bfe7d9efb602265da25f27e:docs/decisions/pi-stops-at-a-parked-phase.md` |

## Decision

`rdm next` offers no phase behind a parked one, whichever run parked it. So autopilot stops there on every host, until a person has dealt with the phase. [The next phase](../specs/lane/autopilot.md#the-next-phase) says what rdm answers.

A person can still start a later phase by its name.

## Why

A later phase would be built on work that is known to be unfinished. That is why [a parked phase ends the run](a-parked-phase-ends-the-run.md), and it is as true for the next run.

The rule is in the answer of rdm, so it holds for everyone who asks for the next phase, and it can be tested.

## Rejected

- **Passing over the parked phase in the next run.** Then stopping the first run only delays the problem.
- **The same rule as text in the skill of each host.** This was the rule before, for pi alone, and so the hosts differed. The text of a skill cannot be tested either.

## What would reopen this

Phases on branches of their own, so that one does not stand on another.
