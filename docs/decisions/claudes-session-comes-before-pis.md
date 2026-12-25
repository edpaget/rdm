# Claude's session comes before pi's

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/session-identity.md` |

## Decision

When the variables of Claude Code and of pi are both set, rdm takes the session of Claude Code. [Sessions](../specs/plan-data/sessions.md) has the whole order.

## Why

Both are set when one program was started from the other, since the inner one inherits the variables of the outer. No order is right both ways, so the less harmful mistake was chosen:

| Order | The mistake | What comes of it |
|---|---|---|
| Claude first | A pi started from Claude Code stages into Claude's changeset | One pi and the session that started it share a changeset |
| pi first | Every Claude Code started from one pi shell stages into pi's changeset | Sessions that know nothing of each other share one, and one commits the work of another |

The first can also be avoided: rdm's extension for pi removes Claude's variables.

## Rejected

**pi first.** It goes against [splitting rather than merging sessions](prefer-splitting-a-session.md).

## What would reopen this

A sign in the environment that says which of the two programs is the inner one.
