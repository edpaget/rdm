# Recorded reviews

What agents find is stored as an ordinary [review](../review/review-lifecycle.md) in the plan repo, like one a person writes. The workflow script writes nothing itself. It returns the commands, in the list `persistCommands` and as one text in `persistScript`, and the caller runs them. On Codex [nothing is stored](codex-runtime.md#who-does-what), and this page does not apply.

For [a document](plan-review-engine.md#arguments) the script returns them unless the argument `persist` is `false`, and for [the change of a phase or task](code-review-engine.md#arguments) when it is `true`, which it is not by default. The review of a plan that is a mere file cannot be stored, nor one of [other commits](code-review-engine.md#without-an-item).

## What is stored

A change is reviewed as [`change/<commit>`](../review/change-reviews.md), and a document under its own name. The review has these [comments](comment-format.md), in this order:

1. Each finding that is still of interest: [what holds the work back](outcomes.md#what-holds-the-work-back) first, then what nobody could check, then the rest.
2. For an `escalated` review, one that says why.
3. The narrower claims that refuters found to hold.
4. The findings that did not hold, but for new ones about [a criterion](criteria.md#what-a-failed-criterion-does), which stay open. They are closed at once with `wont-fix`, so that nobody has to act on them. They have no reply and do not count as [settled](../review/gating-comments.md#settled-findings).

In a review of a change every comment that holds the work back is [gating](../review/gating-comments.md), the one of an `escalated` review included.

The text of the review counts what became of everything the reviewers reported:

`Finder outputs: 6 (7 of 7 reviewers ran) - confirmed 1, could not be run 0, out of scope 0, advisory 1, observations 3, not reproduced 1.`

A paragraph that begins with `Trust model:` follows when the project states no [trust model](../review/guidance-documents.md#trust-model), or when the script was not told. It says that security was not reviewed and what changes that, or what the caller left out.

The review also records [the guidance](../review/change-reviews.md#recorded-guidance) it was judged by. If that cannot be read, the script says so and goes on without it. A change gets the plan it implements. A follow-up gets the review it follows and the comments it checked again.

A review that did not get to an end is stored too, and holds the error. When an argument for the commits of a change [is missing or wrong](code-review-engine.md#refusals), there is nothing to store it for.

## Findings about plan documents

A reviewer of a change can find fault with a plan document, such as the wording of a criterion. It gives the document as `path`: `roadmap/<roadmap>`, `phase/<roadmap>/<phase>`, `task/<task>` or `plan/<plan>`. The comment is then [about that document](../review/code-anchors.md#comments-without-a-passage), and has no place in it.

In the review of a phase, a bare number, or a name such as `phase-1-design`, means a phase of the same roadmap. A bare `design` is not recognized. Then, and when the document does not exist, the comment is stored as one about the whole change.

## Approval

| Outcome | Verdict of the review |
|---|---|
| `reviewed` | `approve` |
| `rework` | `request-changes` |
| `escalated` | `request-changes`, with a text that begins with `[code] escalated:` or `[plan] escalated:` |

The verdict depends on the findings alone, not on whether their places could be stored. Approving a change this way does not make its item `reviewed`: that takes [a status change](../review/reviewed-gate.md).

## Running the commands

All commands are run in one shell, in the order given, because later ones use what earlier ones set. For a change they first check that the checkout is still [the one that was reviewed](../review/review-source.md#pinning). They end with `rdm commit`, which takes [the changes of the session](../plan-data/sessions.md) and no others.

On success they exit with 0, and these are the last two lines of the output:

| Line | Meaning |
|---|---|
| `reviewId=<id>` | The new review |
| `anchorsDegraded=<text>` | Whether comments lost the place they were meant to have: `none`, `partial` or `all` |

A command that fails ends them, with a status other than 0. The review may then be there as a draft, and is not committed. They go on when the guidance cannot be read, and when a finding names a plan document that does not exist.

## Anchors that do not hold

A finding on a change is anchored at its `quote` in the file `path`, or in the file that `location` names when `path` is missing or unusable. One on a document is anchored at its lines. The refuter has looked whether the quote or the lines are right, but not for observations. If it found them wrong, the comment is stored without a place, which does not count as a lost one. When rdm cannot place the anchor, the comment is stored all the same, for the whole change or document, with [the reason](../plan-data/review-comments.md#why-an-anchor-is-missing) in `anchor_state`.

| What happened | `anchor_state` |
|---|---|
| The finding has a quote and names no usable file | `path-missing` |
| There are no commits under review, as for work without code | `outside-hunk` |
| rdm refuses the quote or the lines | [The reason for the refusal](../review/code-anchors.md#when-an-anchor-fails) |

A lost place changes neither the outcome nor the verdict. `rdm review show` has [the number of them](../review/comment-targets.md#the-degraded-anchor-count).

There is one exception. When the source repository does not have the reviewed commit (`head-not-in-source`), the commands stop before the review is submitted:

| Message | Cause | Exit |
|---|---|---|
| `review persist: the source repository does not contain the reviewed head …` | The commit is gone from the source repository, or another one was found | 1 |
