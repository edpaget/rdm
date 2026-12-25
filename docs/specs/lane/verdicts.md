# Verdicts

An agent that made none of the claims, the refuter, checks each [finding](finding.md) that says something is wrong. It starts from the stance that the finding is not true, and gives it a verdict. Observations get none.

## What each verdict means

| Verdict | Given to | Meaning |
|---|---|---|
| `confirmed` | Any claim | The refuter saw the failure, or read the rule and the passages and agrees |
| `not-reproduced` | Any claim | The claim does not hold. `found` says what is there instead |
| `not-behavioral` | A defect of a change | The reproduction only reads text, and so shows no behaviour |
| `pre-existing` | A broken rule or structural problem of a change | True, and there before the change. A broken rule can stand in a line the change left as it was |
| `declared` | A document that relies on something missing | It is missing, and the document or its item [says what will bring it](finding.md#kinds) |
| `could-not-run` | A defect of a change, or any claim about a document | The refuter could not run the reproduction or must not, or could not read what the claim cites |

That a problem is known, documented or put off is no ground for `not-reproduced`. That the rule's own document [does not reach the place](old-violations.md#how-far-a-rule-reaches) is one. [Outcomes](outcomes.md#what-holds-the-work-back) says what follows from each verdict.

## Fields

The reply is `verdicts`, a list with one entry for each finding. There are three forms: for a refuter that runs the defects of a change (`run`), for one that reads the other claims about it (`read`), and for the one of a document (`plan`).

| Field | Refuter | Required | Type | Meaning |
|---|---|---|---|---|
| `finding` | all | yes | string, not empty | Which finding of the call this is about |
| `verdict` | `run` | yes | `confirmed`, `not-reproduced`, `not-behavioral`, `could-not-run` | See [above](#what-each-verdict-means) |
| `verdict` | `read` | yes | `confirmed`, `not-reproduced`, `pre-existing` | The same |
| `verdict` | `plan` | yes | `confirmed`, `declared`, `not-reproduced`, `could-not-run` | The same |
| `found` | all | yes | string, not empty | What the refuter saw |
| `premise` | all | no | object | See [premises](#premises) |
| `premise.document` | all | yes | string, not empty | The path of its document |
| `premise.anchor` | all | yes | string, not empty | Its anchor |
| `correction` | all | no | string, not empty | A narrower claim that does hold. It is stored as a comment of its own and does not hold the work back |
| `quote_ok` | `run`, `read` | no | `true` or `false` | `false` when the quote of the finding is not in the file. The finding stays, without its anchor |
| `repeats` | `run`, `read` | no | string, not empty | The link of a settled comment that the finding repeats. See [premises](#premises) |
| `unchanged` | `run`, `read` | no | `true` or `false` | Whether a finding that [an earlier review confirmed](re-reviews.md#earlier-findings) still fails as it did |
| `ground` | `run`, `read` | no | string | What makes a confirmed finding [serious](outcomes.md#late-reviews), or `none` |
| `ground_evidence` | `run`, `read` | no | string | What shows that |
| `plan_change` | `run`, `read` | no | object | Given when no change that follows the approved plan could avoid the problem. The plan is then what has to change |
| `plan_change.quote` | `run`, `read` | yes | string | The passage of the plan |
| `plan_change.change` | `run`, `read` | yes | string | What it would have to say |
| `inScope` | `run` | no | `true` or `false` | Asked when the call names the approved plan: `false` when the defect was there before, or could be fixed only by adding something new that the plan does not have. In a [follow-up](re-reviews.md#the-follow-up) it is `false` when the defect has nothing to do with the new commits, nor with a fix claimed for the last review |
| `evidence` | `plan` | no | list of objects | The passages the verdict rests on, copied by the refuter itself |
| `evidence[].path` | `plan` | yes | string, not empty | The document or file |
| `evidence[].quote` | `plan` | yes | string, not empty | The passage |
| `lines_ok` | `plan` | no | `true` or `false` | `false` when the lines of the finding are not the ones it is about. The finding stays, without its anchor |
| `contradicts_intent` | `plan` | no | `true` or `false` | Whether one of the passages is in the Intent of the roadmap |

A nested field with `yes` is required where its object is given.

## Calls

There is no limit to the number of claims that are checked. Findings that need the same reading [share a refuter](../../decisions/refuter-calls-are-shared.md):

| Review of | One refuter for | How it works |
|---|---|---|
| A change | The defects of one file. One that names no file has a refuter to itself | It runs their reproductions, one after the other, in [the review's worktree](reproductions.md#the-worktree) |
| A change | All broken rules and structural problems | It reads, and compares with the commit before the change. In a follow-up it compares broken rules with [the one before the whole change of the item](old-violations.md#what-is-looked-for) |
| A document | All claims | It reads, and runs nothing of the project |

A reply is usable when it has exactly one verdict for each finding of the call, and when these hold too:

- In the review of a document, `confirmed` has two passages in `evidence`, or one when something is missing. `declared` is for something missing alone, and quotes the declaration.
- For a finding that an earlier review confirmed, `confirmed` comes with `unchanged`. `not-behavioral` and `pre-existing` are no answers for it.

A [merged](review-pipeline.md#merging) finding gets one verdict. It is `confirmed` when one of its reports is. A broken rule or structural problem of a change is `pre-existing` when at least one report is true, and the change introduced none of the true ones.

A call without a usable reply is made once more. If that fails too, its findings are `could-not-run`, with the error as `found`. The findings of other calls keep their verdicts.

## Premises

A premise is a fact that the project states in a [guidance document](../review/guidance-documents.md) of the kind `premise`, such as whom it trusts. When one takes away the basis of a finding, the reviewer or the refuter names it in `premise`. The finding is then an observation, whatever its verdict. It is not refuted and stays on record.

`repeats` works in the same way, for a finding that was [settled](../review/gating-comments.md#settled-findings) on this item and whose recorded reason still holds. Only a comment that the caller handed over in [`settled`](code-review-engine.md#rules-and-earlier-reviews) counts. Any other link is ignored, and the finding is judged as usual.

A reviewer who claims a weakness in security says in `assumed_attacker` who would use it. Unless a premise says who is trusted, it is to assume that nobody is.

### Without a trust model

In a project that states no [trust model](../review/guidance-documents.md#trust-model), a finding with `assumed_attacker` is an observation, whichever reviewer reported it. No refuter checks it, and it holds nothing back. That goes for a finding of an earlier review too, unless a [criterion](criteria.md#what-a-failed-criterion-does) failed by it: that one is checked again. So is a [merged](review-pipeline.md#merging) one, unless every finding in it depended on an attacker. An older comment that does not say so counts as such only when all its findings came from `security`.

The reviewers are told to report nothing that depends on an attacker. A crash or a wrong result on input that the program is meant to handle is still a finding, without `assumed_attacker`.
