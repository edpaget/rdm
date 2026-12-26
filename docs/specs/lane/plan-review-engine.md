# The plan review script

`rdm-wf-plan-review` takes a roadmap, a phase, a task or an implementation plan through the [review pipeline](review-pipeline.md) before the work begins. Each document gets its own outcome. [Workflow scripts](engines.md) says what holds for each of rdm's scripts.

## Arguments

| Argument | Meaning |
|---|---|
| `task` | Review this task |
| `roadmap` and `phase` | Review this phase. `phase` is text: its number or its file name |
| `roadmap` alone | Review the document of the roadmap, and each phase in `phases` |
| `implementationPlan: true` with `planSlug` | Review this plan in the plan repo |
| `implementationPlan: true` with `planFile` | Review the plan in this file, by its absolute path |

With `implementationPlan`, `task` or `roadmap` and `phase` name the item that the plan implements. The reviewers read its criteria, and do not review it.

Instead of the first three, a text can be given as it is typed after the skill: `--task <task>`, `--roadmap <roadmap>` or `<roadmap> [<phase>]`. The other arguments have to be in an object.

The rest may be left out:

| Argument | Meaning | Without it |
|---|---|---|
| `reviewers` | [Which reviewers run](reviewers.md#choosing-them), as a list of names. It holds for each document | Those that suit the document |
| `persist` | `false` for a review that is not stored | The commands that [store it](recorded-reviews.md) are returned, except for `planFile` |
| `rdmBin`, `project`, models and efforts | [As for the other scripts](engines.md#the-binary-and-the-project) | |

`persist` can also be `true`, `{}` or `{ on: "<document>" }`. For a plan `on` has to be the plan under review. For several documents it is ignored, and each review is stored with its own.

### Rules and earlier reviews

The script cannot look these up itself:

| Argument | Meaning | Without it |
|---|---|---|
| `priorReviews` | The earlier reviews of the document: what `rdm review list --on <document> --format json` prints | The review counts as a first [round](outcomes.md#what-follows), and the summary says that the round is unknown |
| `wontFixedTexts` | The titles of tasks closed `wont-fix`. A finding that has most of its words in one of them is [`wont-fixed`](outcomes.md#what-holds-the-work-back) | No finding is |
| `rules` | The project's rules, as a list of `path`, `kind` and `trust_model`: the entries of `documents` in `rdm guidance list --stage plan --format json` | No rule is known to be of the kind `architecture`, so one that is broken again is [no reason to ask a person](outcomes.md#what-follows). Findings that [depend on an attacker](verdicts.md#without-a-trust-model) count, and the result says that nobody told whether there is a trust model |

### Phases and Intent

| Argument | Meaning | Without it |
|---|---|---|
| `phases` | The phases of a roadmap, as a list of `stem`, `status` and `priorReviews`. The first two are in `rdm roadmap show --format json`, and the third is what `priorReviews` is for one document. A phase that is `done` or `wont-fix` is not reviewed, but the roadmap's reviewer compares it with the others | The document of the roadmap is reviewed alone |
| `intentRecorded` | `true` if the roadmap of a phase has [an `## Intent` section](reviewers.md#reviewers-of-a-document) | Nobody compares the phase with it |

### The checkout

`source`, `base`, `expectedHead` and `expectedBranch` say in which checkout the reviewers look at the code, as `rdm review source` prints it. Without them they look at the one they were started in.

The four are given together or not at all. With `planSlug` or `planFile` they need the item that the plan implements. The document of a roadmap is reviewed without them, since a roadmap has no checkout that rdm could check.

## Result for an item

For a roadmap, a phase or a task:

| Key | Meaning |
|---|---|
| `kind` | `roadmap`, `phase` or `task` |
| `units` | A list with [an entry](#units) for each document that was reviewed |
| `skippedPhases` | The phases that were passed over because they are `done` or `wont-fix`, with `stem` and `status` |
| `failedUnits` | The documents whose review failed, such as `phase/design`. They are not in `units`, but `summary` names them too |
| `failedUnitPersist` | For each of them `kind`, `ident`, the error as `failure`, and the commands that store it. It is there unless `persist` is `false` |
| `summary` | One line on the whole |
| `outcome`, `reason`, `acTable`, `consolidation`, `coverage`, `findings`, `record`, `roundNote`, `persistCommands`, `persistScript` | For a phase or task, those of its one entry. A roadmap has none of them |
| `failure` | The error, when the review of a phase or task failed. `outcome` is then `escalated`. Neither is there if `persist` is `false` |

## Units

| Key | Meaning |
|---|---|
| `kind`, `ident`, `roadmap` | The document: `ident` is its slug or file name, and `roadmap` that of its roadmap |
| `outcome` | [`reviewed`, `rework` or `escalated`](outcomes.md#what-follows) |
| `round` | Which round this was |
| `roundUnknown` | `true` when `priorReviews` was not given |
| `findings` | The [findings](finding.md) that hold, with `disposition` and what the refuter said |
| `newlyReported`, `repeats` | The same ones, divided into those that the last round did not report and those it did. This has no bearing on the outcome |
| `status` | `null`: a review of a plan changes no status |
| `reason` | For `escalated`, `[plan]` and what a person has to decide. Otherwise empty |
| `summary` | What was found, what did not run, and the note of [`trustModel`](code-review-engine.md#coverage-and-merging) |
| `acTable` | The table of [criteria](criteria.md) of the document, or `null` |
| `consolidation`, `coverage` | [What was merged, and who ran](code-review-engine.md#coverage-and-merging) |
| `record` | [What became of every finding](#the-record) |
| `roundNote` | A text on the round for the document itself. It is there unless the outcome is `reviewed` |
| `persistCommands`, `persistScript` | The commands that store the review |

### The record

`record` has what [the stored review](recorded-reviews.md#what-is-stored) is made from: how many findings there were (`produced`), and after merging (`units`); the counts of `reviewers` and `dispositions`; the findings that were `dropped`; and the `corrections` of refuters.

### Round notes

A skill can add `roundNote` to the document, for people who read it. The script does not read it back: it takes the round from `priorReviews`.

## Result for a plan

| Key | Meaning |
|---|---|
| `kind` | `implementation-plan` |
| `planSlug`, `planFile` | The one that was reviewed |
| `outcome`, `reason`, `summary`, `findings` | As in [an entry for a document](#units) |
| `consolidation`, `coverage`, `record` | The same |
| `persistCommands`, `persistScript` | The commands that store the review, for `planSlug` |
| `failure` | The error, when the review failed. `outcome` is then `escalated` |

A plan has no rounds in its result: how often it may be revised is [for the driver](escalation.md#bounds) to say. A review that fails and could not be stored, since it is of a file or `persist` is `false`, ends the script with the error.

## Refusals

These end the script with an error before an agent is started:

| Message | Cause |
|---|---|
| `plan-review: no target …` | There is nothing to review in the arguments |
| `plan-review: --implementation-plan names no document …` | Neither `planSlug` nor `planFile` is there |
| `plan-review: planSlug <plan> and planFile <file> both name the plan under review …` | Both are |
| `plan-review: planSlug <plan> requires --implementation-plan …` | It was given without `implementationPlan`. `planFile` has the same message |
| `plan-review: a source pin needs all four of source/base/expectedHead/expectedBranch …` | One is missing, and the message names it |
| `plan-review: base must be a full hex commit id (got "<text>")` | The commit is short, or none. The same goes for `expectedHead` |
| `plan-review: source is pinned but no item to bind it to …` | A plan with a checkout, without the item it implements |
| `plan-review: persist must be omitted …` | `persist` has another form |
| `plan-review: persist.on <document> disagrees with planSlug <plan> …` | `persist.on` is not the plan under review |
| `review: the caller-supplied reviewer set resolved to NO reviewer …` | [`reviewers`](reviewers.md#refusals) names none |

A wrong effort is [no error of this kind](engines.md#refused-arguments): the review of each document fails with it.
