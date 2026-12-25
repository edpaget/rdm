# rdm itself refuses `reviewed` without a plan and a review

| | |
|---|---|
| **Decided** | 2026-09-13 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/subagent-dispatch-enforcement.md` |

## Decision

Where the gate is enabled, rdm refuses to set `reviewed` on a phase or task unless its records show an approved plan and an approving review of the change. [The gate for `reviewed`](../specs/review/reviewed-gate.md) states the conditions, and [gate settings](../specs/review/gate-settings.md#the-override) how a person overrides them.

## Why

The skills ask one agent to plan, another to review the plan, another to write the code and another to review it. A weaker model often does all of it itself, in one context. Its review of its own work is no check.

Instructions cannot prevent this. A step that was skipped leaves no trace, and the item is completed anyway.

When rdm refuses the last write, a model that skipped a review can finish only by writing a false one. The record then shows what happened. The rule is also the same for every tool that runs rdm.

## Rejected

**Relying on the wording of the skills.** Seven techniques were weighed, and all seven are in use because they are cheap: orders in place of descriptions, an explicit ban on doing the work inline, announcing each agent before starting it, a check before going on, repeating the rule where it applies, a named example of the failure, and a numbered list. They make the failure rarer. They cannot show that it did not happen.

## What would reopen this

None was recorded. The decision rests on instructions not being enforceable from inside the model that follows them.
