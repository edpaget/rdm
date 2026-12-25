# Comments of an approving plan review are worked on

| | |
|---|---|
| **Decided** | 2026-11-11 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/autonomous-loop.md` |

## Decision

A review can approve a plan and still leave comments. The implementer gets them together with the plan, and says of each what it did about it. Before the item becomes `reviewed`, each is closed: with the commit that dealt with it, or with a reason. [Before `reviewed`](../specs/lane/triage.md#before-reviewed) says how.

## Why

An approval says that the work can begin. It does not say that the remarks are worth nothing. As they hold nothing back, nobody would have to look at them, and they would stay open for good.

The implementer is the one who can use them, since it has both the plan and the code before it.

## Rejected

- **Working through them before the work begins.** That would make every remark hold the plan back, and change a plan that was just approved.
- **A round of their own at the end.** Commits after the last code review would make its approval out of date.

## What would reopen this

None was recorded.
