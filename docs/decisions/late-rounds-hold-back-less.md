# Late rounds hold back only what is serious

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/escalation-protocol.md` |

## Decision

After two rounds of fixes, a confirmed finding on a change holds the work back only when it is serious. Smaller ones are recorded and become tasks. After four rounds a serious one goes to a person. [Late reviews](../specs/lane/outcomes.md#late-reviews) says what is serious and how rounds are counted.

## Why

Every fix can bring one more small defect. A review that asks for another round over each of them need not come to an end, even if every round makes [progress](rework-is-bounded-by-progress.md).

- **The measure is the consequence,** not the size of the fix. A failed criterion, lost data, a security hole, a regression or a broken rule of the architecture is worth another round at any time.
- **When it is unclear, it is serious.** A refuter that does not say, or not in a usable way, does not let anything through.
- **The rounds are counted from the stored reviews,** so that a new session or a new plan does not start the count again.

After four rounds the question is no longer what to fix, but whether the plan is right. That is a person's to answer.

## Rejected

**Ending the work after a number of rounds.** The work would stop over findings that need not have held it up.

## What would reopen this

None was recorded.
