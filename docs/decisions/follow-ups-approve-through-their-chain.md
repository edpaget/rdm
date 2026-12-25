# A follow-up approves only together with its chain

| | |
|---|---|
| **Decided** | 2026-11-11 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/core-enforced-gates.md` |

## Decision

An approving [follow-up](../specs/review/follow-ups.md) counts for the gate only if each review it builds on holds, back to a full one. [Follow-up chains](../specs/review/reviewed-gate.md#follow-up-chains) lists what each has to meet.

## Why

- **A follow-up saw only the newest commits.** Its approval says nothing about the rest. The reviews before it do.
- **Small fixes get a small review.** A full review after each round of fixes costs a lot, and the approval of the old commit was then often waived instead.
- **Work that was sent back can still be approved.** The follow-up says which gating comments it checked again. The last one has to name those of every review behind it, because a later commit can undo an earlier fix.
- **All reviews of a chain are of one plan.** The phases of a roadmap share a branch, and one of them must not stand on the full review of another.

## Rejected

- **Counting an approving follow-up by itself.** It would approve commits that nobody approved.
- **Checking in the gate again that one commit is behind the other.** `rdm review start --follows` does this once, and it cannot change for two given commits. The gate has no access to the source in every place it runs.
- **Ending the search at a broken chain.** A full review of the same commit beside it is enough.

## What would reopen this

None was recorded.
