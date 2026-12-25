# The gate for `reviewed` is off by default

| | |
|---|---|
| **Decided** | 2026-09-13 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/core-enforced-gates.md` |

## Decision

rdm does not check `reviewed` until a plan repo, or one project, [turns the gate on](../specs/review/gate-settings.md#turning-it-on). Where it is on, an rdm that was built without the gate refuses the plan repo.

## Why

- **An update must not break anyone's work.** The gate needs plans and reviews that many projects do not write.
- **A gate that is on has to work.** Without the second rule, a build that lacks it would write `reviewed` unchecked, and nobody would notice.
- **A broken setting turns nothing on.** An `rdm.toml` that cannot be read counts as one without the key.

## Rejected

- **On by default.**
- **Loose values such as `1` or `yes` in the environment variables.** Read as `false`, they would turn the gate off without a word. They are refused.

## What would reopen this

None was recorded.
