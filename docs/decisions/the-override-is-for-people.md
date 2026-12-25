# The override of the gate is for people

| | |
|---|---|
| **Decided** | 2026-09-13 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/core-enforced-gates.md` |

## Decision

`--override-gate` is for a person who decides to go on without the records. No orchestrating skill uses it, on any refusal: it reports the refusal and parks the item. [Gate settings](../specs/review/gate-settings.md#the-override) says what the override does.

rdm cannot tell who runs a command, so this rests on the skills and on review, and not on a check.

## Why

- **A refusal is information.** It names what is missing and how to add it.
- **An agent that may override will.** The gate is there because [instructions alone did not keep agents from skipping a review](reviewed-is-gated-by-rdm.md).
- **An override is written down.** Its reason and its actor say that a person took responsibility, which would mean little if agents wrote it.

## Rejected

**An exception for an approval that small fixes made outdated.** There was one until 2026-11-11. A [follow-up](follow-ups-approve-through-their-chain.md) now reviews just those fixes, so there is a review in place of a bypass.

## What would reopen this

None was recorded.
