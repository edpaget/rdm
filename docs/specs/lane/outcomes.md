# Outcomes

A review of a document, or of the change of a phase or task, ends in one of three outcomes: `reviewed`, `rework` or `escalated`. It follows from [the verdicts](verdicts.md) by fixed rules, and no agent has a say in it. A review of [other commits](code-review-engine.md#without-an-item) returns its findings and no outcome. Findings have no severity: what counts is whether a claim was confirmed.

## What holds the work back

Each finding has a disposition, which says what became of it:

| Disposition | Which findings | Holds the work back |
|---|---|---|
| `confirmed` | Of a change: a defect that was seen, a broken rule of the kind `architecture`, a structural problem. Of a document: any confirmed claim | Yes |
| `could-not-run` | A claim that nobody could check | It needs a person, except a broken rule of a change that would only be `advisory` |
| `let-through` | One confirmed in a [late review](#late-reviews) that is not serious | No |
| `out-of-scope` | A confirmed defect of a change with `inScope: false` | No |
| `advisory` | A broken rule of a change that is not known to be of the kind `architecture` | No |
| `observation` | One without evidence, with a premise, that repeats a settled comment, or that depends on an attacker [without a trust model](verdicts.md#without-a-trust-model); and the verdicts `not-behavioral`, `pre-existing` and `declared` | No |
| `not-reproduced` | A claim that does not hold. A new one about a [criterion](criteria.md#what-a-failed-criterion-does) is an `observation` instead | No. Its comment is stored closed |
| `wont-fixed` | A finding on a document that says the same as a task closed `wont-fix`, from the list that the caller gave in [`wontFixedTexts`](plan-review-engine.md#rules-and-earlier-reviews) | No. The same |

A broken rule that is `pre-existing` comes with [a command that files it as a task](old-violations.md).

Two kinds of confirmed defects are never `out-of-scope`: a [criterion that failed](criteria.md#what-a-failed-criterion-does), and one that an earlier review confirmed.

## What follows

| Outcome | Meaning |
|---|---|
| `reviewed` | Nothing holds the work back |
| `rework` | It is changed and reviewed again |
| `escalated` | A person has to decide something first. The reason says what |

The first line that applies decides.

**For a change:**

1. A reviewer did not run, or there is no table of criteria with at least one row, or it has a criterion twice: `escalated`. A [follow-up](re-reviews.md#the-follow-up) needs no table.
2. A finding of an earlier review is confirmed, and [still fails as it did](../../decisions/rework-is-bounded-by-progress.md): `escalated`.
3. There were four or more fix rounds, and a finding is confirmed: `escalated`. A person chooses between a new plan and another round.
4. A finding is confirmed: `rework`.
5. A claim that would have held the work back is `could-not-run`: `escalated`.
6. Otherwise: `reviewed`.

On Codex lines 2 and 3 do not apply, and line 1 [checks less](codex-runtime.md#who-does-what).

**For a document:**

1. A reviewer could not read what it was to review: `escalated`.
2. A confirmed defect contradicts the Intent of the roadmap: `escalated`.
3. A rule of the kind `architecture` is broken, and either the last review that agents finished confirmed that too, or a comment on it was closed `wont-fix` with a reply: `escalated`. The planner and the rule disagree.
4. A finding is confirmed: `rework`.
5. A claim is `could-not-run`: `escalated`.
6. Otherwise: `reviewed`.

Line 3 looks at the earlier reviews that the caller hands over in [`priorReviews`](plan-review-engine.md#rules-and-earlier-reviews). Without them it does not apply.

A roadmap, phase or task that is still not `reviewed` in its third round, or a later one, is `escalated`. Every review in `priorReviews` that is no draft counts as a round, also one that a person wrote. Without the list each review is a first round. For a plan there is no such limit.

## Late reviews

A fix round is a move of `HEAD` after a review of the change. The script counts the commits, other than the present one, at which submitted reviews of the item were made. After two fix rounds a review is late: a confirmed finding then holds the work back only when it is serious.

| Serious because of | The finding |
|---|---|
| `acceptance-criterion` | A criterion of the item does not hold |
| `architecture-rule` | A rule of the kind `architecture` is broken |
| `data-loss` | Data is lost or damaged |
| `security-hole` | Somebody can do what they must not. No ground [without a trust model](verdicts.md#without-a-trust-model) |
| `regression` | Something that worked before no longer does |
| `unreadable` | The refuter did not say, or not in a usable way |

One for which the refuter answered `none` is `let-through`. If the caller does not hand over the earlier reviews in [`prior.reviews`](code-review-engine.md#rules-and-earlier-reviews), the number of rounds is unknown, and no review is late. On Codex [none is](codex-runtime.md#who-does-what).

## The status

| Outcome of a change | Status for the phase or task | Text of the reason begins with |
|---|---|---|
| `reviewed` | `reviewed` | |
| `rework` | `in-progress` | |
| `escalated` | `blocked` | `[code]` |

The script returns the status and does not set it. That is for the caller, and [the gate for `reviewed`](../review/reviewed-gate.md) can still refuse it. An item that is `reviewed` becomes `done` when [it lands](../review/landing.md).

The outcome for a document comes with no status. The reason of an `escalated` one begins with `[plan]`.
