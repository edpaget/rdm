# Findings

A finding is one thing a [reviewer](reviewers.md) says about the change or the document under review. It carries the evidence with which a second agent can check it, and no grade: whether it holds the work back is decided [after it was checked](outcomes.md).

## Kinds

| `kind` | What it says | Evidence in the review of a change | Evidence in the review of a document |
|---|---|---|---|
| `defect` | Something does not work, or cannot | `reproduction` | `places`, two or more passages that cannot all hold; or `missing`, with the step that relies on it in `places` |
| `violation` | A written rule of the project is broken | `rule`, with `path`, `quote` and `symbol` of the code that breaks it: changed lines, or [others in a file the change touches](old-violations.md) | `rule`, with the step in `places` |
| `structural` | Code is put in the wrong place, or there twice | `problem`, and two or more `places` | The same |
| `observation` | Anything else worth recording | None | None |

A finding becomes an `observation` when it lacks the evidence of its kind, when its reviewer may not raise that kind, or when it depends on an attacker in a project [without a trust model](verdicts.md#without-a-trust-model). It is not dropped, and its comment says what it was claimed to be.

What a document relies on is no defect when it is declared as still to come. That is so when the item has the tag `depends-unlanded`, or when the document names the phase, roadmap, task or plan that will bring it. "A later change adds this" declares nothing.

A reviewer does not run its own `reproduction.command`. `reproduction.observed` is what it expects from reading the code, and a [refuter](verdicts.md) runs the command.

### The kind of a rule

A rule is broken in a [guidance document](../review/guidance-documents.md) of the kind `architecture` or `practice`. The script looks the kind up in `rules`, which the caller takes from `rdm guidance list` for [a change](code-review-engine.md#rules-and-earlier-reviews) or [a document](plan-review-engine.md#rules-and-earlier-reviews), and does not go by the reviewer. On Codex the runtime [reads the list itself](codex-runtime.md#targets). In the review of a change, breaking a rule holds the work back only when it is known to be `architecture`. In the review of a document, breaking any rule does.

## Fields

| Field | Review | Required | Type | Meaning |
|---|---|---|---|---|
| `id` | all | yes | string, not empty | A short name |
| `kind` | `code` | yes | `defect`, `violation`, `structural`, `observation`. `structural` is for `architecture` and `follow-up` | See [kinds](#kinds) |
| `kind` | `plan` | yes | `defect`, `violation`, `structural`, `observation`. `structural` is for `architectural-fit` | See [kinds](#kinds) |
| `concern` | all | yes | string | The reviewer that raised it |
| `category` | all | no | string | A kind of weakness, such as `path-traversal`. Nothing depends on it |
| `location` | all | yes | string | Where it is, for a person to read |
| `what_fails` | all | yes | string | The problem |
| `why` | all | no | string | The cause, or the rule or criterion it is about |
| `recommendation` | all | no | string | A fix |
| `premise` | all | no | object | A [premise](verdicts.md#premises) of the project that takes away the basis of the finding. It is then an observation |
| `premise.document` | all | yes | string, not empty | The path of its document |
| `premise.anchor` | all | yes | string, not empty | Its anchor |
| `assumed_attacker` | `code` | `security` | string, not empty | Who would use the weakness, and what access they have |
| `assumed_attacker` | `plan` | no | string, not empty | The same |
| `rule` | all | no | object | The broken rule |
| `rule.source` | all | yes | string, not empty | The path of its document |
| `rule.anchor` | all | yes | string, not empty | Its anchor |
| `rule.text` | all | yes | string, not empty | Its words |
| `problem` | all | no | `duplicated-logic`, `wrong-direction-dependency`, `second-mechanism`, `bypassed-boundary` | What is wrong with the structure |
| `places` | all | no | list of objects | The passages that show it |
| `places[].path` | all | yes | string, not empty | A file, or in the review of a document also a document, such as `plan/lock` |
| `places[].quote` | all | yes | string, not empty | The passage, word for word |
| `path` | `code` | no | string, not empty | The file `quote` is from, or the document the finding is about, such as `task/fix-login` |
| `quote` | `code` | no | string, not empty | A passage of that file, word for word. The [comment](recorded-reviews.md) is anchored there |
| `symbol` | `code` | no | string | For a `violation`: [the named item](../plan-data/task-file.md#the-fingerprint-of-a-deviation) that encloses `quote`. Empty when nothing named does. Left out, the finding does not say |
| `repeats` | `code` | no | string, not empty | The link of a [settled comment](../review/gating-comments.md#settled-findings) this repeats. It is then an observation |
| `reproduction` | `code` | no | object | How the failure is seen |
| `reproduction.command` | `code` | yes | string, not empty | What to run, from the root of a clean checkout |
| `reproduction.expected` | `code` | yes | string, not empty | What it should give |
| `reproduction.observed` | `code` | yes | string, not empty | What it gives |
| `start_line` | `plan` | no | whole number from 1 | The first line of the passage, in the document as it was printed |
| `end_line` | `plan` | no | whole number from 1 | Its last line. The first when left out |
| `missing` | `plan` | no | string, not empty | What the document relies on and does not exist |

A nested field with `yes` is required where its object is given.

## The reply of a reviewer

| Field | Review | Required | Type | Meaning |
|---|---|---|---|---|
| `findings` | `code` | `correctness`, `tests`, `architecture`, `api-docs`, `changelog`, `security`, `follow-up` | list of objects | The findings. Empty when there are none. A list nested once more, as `{ findings: [...] }`, is accepted and flattened |
| `findings` | `plan` | `scope`, `specification`, `intent-alignment`, `code-change`, `confirmation`, `architectural-fit` | list of objects | The same |
| `could_not_start` | all | no | string, not empty | The error that kept the reviewer from reading what it was to review. Then [it did not run](review-pipeline.md#when-an-agent-fails), whatever else it says |
| `ac` | `code` | `ac` | list of objects | The [criteria](criteria.md), from `ac` alone |
| `ac` | `plan` | `acceptance-criteria` | list of objects | The same, from `acceptance-criteria` alone |

The two reviewers of the criteria can leave out `findings`, because each criterion that is not shown to hold [becomes a finding](criteria.md#what-a-failed-criterion-does) by itself.
