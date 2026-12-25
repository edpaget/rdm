# Rework goes on while it makes progress

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/escalation-protocol.md` |

## Decision

Rounds of fixing after a code review have no fixed number. Each has to bring something new: a finding that was not there before, or one that now fails in another way. If a finding fails just as it did, the item goes to a person. So it does when the project's own checks fail as they did before in the run. [Bounds](../specs/lane/escalation.md#bounds) lists all of them.

[Late rounds hold back less](late-rounds-hold-back-less.md) is what keeps this from going on for ever.

## Why

- **A count stops work that is getting somewhere.** With a number, an item goes to a person when it is reached, also when one more round would finish it.
- **A count lets useless rounds happen.** A fix that changed nothing shows after one round that the agent does not see the problem. A second try with the same knowledge seldom helps.

A person who is asked now has a question to answer, and not only a number that ran out.

## Rejected

**A fixed number of rounds,** which was the rule before: two in a dispatch and one more dispatch by the autopilot, with an option to set another. The option was removed with it. Plans still have a number.

## What would reopen this

None was recorded.
