# Judging criteria

One reviewer in each mode judges every acceptance criterion of an item: `ac` whether a change meets it, and `acceptance-criteria` whether it can be met and shown to be. The result is a table with one row for each criterion, those that hold included. The change of a phase or task is not approved without such a table: it is [`escalated`](outcomes.md#what-follows), except in a follow-up and [on Codex](codex-runtime.md#who-does-what).

## Fields

| Field | Review | Required | Type | Meaning |
|---|---|---|---|---|
| `criterion` | all | yes | string, not empty | The criterion, word for word |
| `verdict` | all | yes | `demonstrated`, `failed`, `not-demonstrable` | See [below](#verdicts-of-a-criterion) |
| `command` | all | no | string | The test or command that shows it |
| `why` | all | no | string | The reason for a verdict other than `demonstrated` |
| `rewrite` | all | no | string | A criterion to put in place of one that is `not-demonstrable` |
| `output` | `code` | no | string | What the command prints |
| `location` | `code` | no | string | The code at fault, as `src/login.rs:5` |
| `places` | `plan` | no | list of objects | The two passages that cannot both hold |
| `places[].path` | `plan` | yes | string, not empty | The document |
| `places[].quote` | `plan` | yes | string, not empty | The passage |
| `start_line` | `plan` | no | whole number from 1 | The first line of the criterion |
| `end_line` | `plan` | no | whole number from 1 | Its last line |

## Verdicts of a criterion

| Verdict | Of a change | Of a document |
|---|---|---|
| `demonstrated` | `command` shows that it holds, with `output` | It states behaviour, and `command` would show it |
| `failed` | `command` shows that it does not | It contradicts another criterion, or the document's own approach makes it impossible |
| `not-demonstrable` | No command can show it either way | It is not a criterion that a command could show, as when it is about the wording of a document |

The reviewer does not run the command. `output` is what it expects from reading the code.

A command that only reads text shows no behaviour.

What the item or its approved plan puts off to a later change makes a criterion `not-demonstrable`. What only the change itself says is put off is missing, and the criterion `failed`.

## What a failed criterion does

A criterion that is not shown to hold becomes a [finding](finding.md) with the id `criterion-<n>`, and is merged and stored like others:

| The row | Its finding |
|---|---|
| `failed`, with its evidence | A `defect`, which a refuter checks. Confirmed, it holds the work back, and is never out of scope |
| `failed`, without evidence | An `observation` |
| `not-demonstrable` | An `observation` that recommends the `rewrite` |
| `demonstrated`, without `command`, or for a change without `output` | An `observation` |

The result has the table in `acTable`, with the verdicts that are left after checking. A row whose finding ended as an observation is `not-demonstrable`. So is a `failed` one when the refuter did not see the failure, and its comment stays open, since the doubt is worth a look. One that nobody could check stays `failed`. A row that a finding is about has these too:

| Key | Meaning |
|---|---|
| `finding` | The id of the finding |
| `disposition` | [What became of it](outcomes.md#what-holds-the-work-back) |
| `found` | What the refuter saw |
| `claimed` | The reviewer's verdict, when the final one is another |

A document without criteria has an empty table, which is no failure. For a change an empty table is as good as none, and so is one that has a criterion twice. On Codex [a repeated one is not noticed](codex-runtime.md#who-does-what).

## When the table is unusable

A reply in which a row has no criterion or another verdict counts as [no reply](review-pipeline.md#when-an-agent-fails), whatever findings come with it. The reviewer is not asked again.
