# The code review script

`rdm-wf-review-refute-fix` takes the commits of a phase or task through the [review pipeline](review-pipeline.md). It returns the outcome, the findings, and the commands that store the review. [Workflow scripts](engines.md) says what holds for each of rdm's scripts.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `roadmap` and `phase`, or `task` | yes | The item. `phase` is a number or a file name. Without an item, [another form of review](#without-an-item) is made |
| `source`, `base`, `expectedHead`, `expectedBranch` | yes | The commits, as `path`, `base`, `head` and `branch` of [`rdm review source`](../review/review-source.md#what-it-reports). The two commits are given in full |
| `noCode` | no | `true` for work that has [no commit](../review/review-source.md#without-code) |
| `implements` | no | The approved plan, as `plan/<plan>`. The agents read it. Without it, rdm looks for the plan when the review is stored |
| `reviewers` | no | [Which reviewers run](reviewers.md#choosing-them), as a list of names |
| `worktreeId` | no | [Leave to run the change's code](reproductions.md#who-allows-it), and a name for the worktree this is done in |
| `persist` | no | `true` for the commands that [store the review](recorded-reviews.md). They are left out otherwise |
| `gate` | no | `true` for the commands that write [the status](#the-status) |
| `rdmBin`, `project`, models and efforts | no | [As for the other scripts](engines.md#the-binary-and-the-project) |

`persist` can also be written `{ on: "change/<commit>" }`, where the commit has to be `expectedHead`.

### Rules and earlier reviews

None of these is required. The script cannot look them up itself, so what is left out has no effect on the review:

| Argument | Meaning | Without it |
|---|---|---|
| `rules` | The project's rules, as a list of `path`, `kind` and `trust_model`: the entries of `documents` in `rdm guidance list --stage review --at <base> --format json` | No broken rule [holds the work back](outcomes.md#what-holds-the-work-back). [Security](reviewers.md#security) is reviewed, and the result says that nobody told whether there is a trust model |
| `knownDeviations` | The tasks of the project, as [`rdm task list --status all --format json` prints them](old-violations.md#known-deviations) | An [old violation](old-violations.md) that is on record is reported again, with a command that creates nothing |
| `settled` | What was decided on this item before, as [the links that `rdm review settled` prints](re-reviews.md#what-is-handed-over) | A finding that was turned down before can hold the work back again |
| `prior` | The last review of the change, an object with [these keys](re-reviews.md#what-is-handed-over) | The whole change is reviewed, and no earlier finding is checked again |
| `prior.gating` | The comments that held earlier reviews back | No earlier finding is checked again |
| `prior.reviews` | The earlier reviews of the change | No review counts as [late](outcomes.md#late-reviews) |

An empty list in `rules` says that the project has no guidance document, and so no trust model. When the list could not be read, the argument is left out instead. Entries without `trust_model` do not tell either, unless another one has `true`.

For a [follow-up](re-reviews.md#the-follow-up) the rules are those that its last review was judged by: `--at-review <review>` takes the place of `--at <base>`.

## Result

| Key | Meaning |
|---|---|
| `roadmap`, `phase`, `task` | The item, as it was given |
| `outcome` | [`reviewed`, `rework` or `escalated`](outcomes.md#what-follows) |
| `status` | [The status](outcomes.md#the-status) that goes with it |
| `writesCompletion` | `true` for `reviewed`. It says that the item may become `done` when it lands |
| `summary` | The outcome and the first findings in one line, [what did not run](review-pipeline.md#when-an-agent-fails), and the note of [`trustModel`](#coverage-and-merging) |
| `reason` | For `escalated`, `[code]` and what a person has to decide. Otherwise empty |
| `source` | The commits that were reviewed: `item`, `path`, `base`, `head`, `branch`, `noCode`. `null` when an argument for them is missing or wrong |
| `acTable` | The table of [criteria](criteria.md#what-a-failed-criterion-does), or `null` |
| `findings` | The [findings](finding.md) that hold, with `disposition` and what the refuter said. What holds the work back is first. An [old violation](old-violations.md#what-a-finding-gets) has `fingerprint`, and `fileCommand` or `notFiled` |
| `reviewConsolidation`, `reviewCoverage` | [What was merged, and who ran](#coverage-and-merging) |
| `reReview` | [Which review was needed](re-reviews.md#which-review-is-needed). This and the next are there with `prior` alone |
| `fixRounds` | [How many fix rounds](outcomes.md#late-reviews) came before, or `null` |
| `follows` | The review that a follow-up follows |
| `unreadableGating` | Links of [earlier comments that could not be read](re-reviews.md#earlier-findings), if there are any |
| `persistCommands`, `persistScript` | The commands that store the review |
| `persistDegraded` | How many comments ask for a place in a file (`requested`), for how many of them it is clear already that they get none (`degraded`), and whether that is all of them (`all`). What storing them came to is in [the output of the commands](recorded-reviews.md#running-the-commands) |
| `gateCommands`, `gateScript` | The commands that write the status |
| `worktreeCleanupScript` | Removes the worktree of the reproductions. It is there with `worktreeId`, and does no harm when there is none to remove |

What did not survive is not in `findings`, but in the stored review alone.

When the last review still stands, `reReview` is `none`, and the result has the item, `reReview`, `source` and `summary` alone: no outcome, no status and nothing to store.

### Coverage and merging

`reviewCoverage` names reviewers in `selected`, `ran`, `failed` and `retried`. `complete` says whether all that were selected ran, and `acTableAbsent` whether the table of criteria is missing although `ac` was selected. `stopped` has each one that could not read what it was to review, with its error, and `cross` those of a second provider.

`trustModel` is there unless the project states a [trust model](../review/guidance-documents.md#trust-model). Its `state` is `none`, or `unknown` when `rules` does not tell. Its `note` says what that meant for the review and what changes it.

`reviewConsolidation` counts the findings as they were reported (`produced`) and after merging (`units`). `collapsed` is the difference. `clustering` says how the merging agent fared.

`rdm-wf-plan-review` returns the same as `coverage` and `consolidation`.

### The status

`gateCommands` set the item to `needs-review`, then to `status`, and show it. Both changes are [bound to the reviewed commits](../review/review-source.md#binding-a-status-change). They are staged and not committed. An `escalated` review has no such commands, since the reason has to be written too.

The skills do not ask for them. They write the status themselves, after the comments are dealt with.

## Without an item

A call with neither `task` nor both `roadmap` and `phase` reviews what the argument `context` describes:

| Key of `context` | Meaning |
|---|---|
| `target` | In words, what to review |
| `sourceCommand`, `itemCommand` | Commands with which the agents get the change and the text it is judged by |
| `rules`, `reviewers`, models and efforts | As above, but inside `context` |

With `mode: "plan"` the [reviewers of a document](reviewers.md#reviewers-of-a-document) do this, also when an item is named.

The result has no outcome and no status, and there is nothing to store it with:

| Key | Meaning |
|---|---|
| `mode` | `code` or `plan` |
| `survivors` | The findings that hold |
| `consolidation`, `coverage` | [What was merged, and who ran](#coverage-and-merging) |

No reproduction is run, so what a reviewer reports as a defect of a change is `could-not-run`.

## Refusals

These end the script with an error, before a result:

| Message | Cause |
|---|---|
| `review-refute-fix: pass either { task } or { roadmap, phase }, not both …` | Two items were named |
| `review-refute-fix: worktreeId must be 1 to 64 lowercase letters, digits and "-" …` | The name has another form |
| `review-refute-fix: worktreeId requires { roadmap, phase } or { task } …` | It was given without an item |
| `review-refute-fix: knownDeviations must be the array that "rdm task list --status all --format json" prints …` | It is no list, or an entry lacks its `slug` or `status`, or has `fingerprints` that are no list of text |
| `review-refute-fix: knownDeviations requires { roadmap, phase } or { task } …` | It was given without an item |
| `review-refute-fix: persist requires { roadmap, phase } or { task } …` | The same for `persist` |
| `invalid persist option` | `persist` is something else than `true`, `false` or an object. This and the next come after the review, which is lost |
| `source-bound persistence cannot target a different artifact` | `persist.on` is not the reviewed commit |

These give a result with the outcome `escalated` and the message in `reason`:

| Message | Cause |
|---|---|
| `review-refute-fix: <argument> is required for a source-bound code review …` | One of the four arguments for the commits is missing. The message has the command that prints them |
| `review-refute-fix: <argument> must be a full hex commit id (got "<text>")` | `base` or `expectedHead` is short, or no commit |
| `review: the caller-supplied reviewer set resolved to NO reviewer …` | [`reviewers`](reviewers.md#refusals) names none |
| `review-refute-fix: every code dimension finder failed …` | No reviewer gave an answer |

The last two end the script with an error when there is no item.
