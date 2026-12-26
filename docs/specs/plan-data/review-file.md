# Review file

`projects/<project>/reviews/<id>.md` holds a review of a plan document or of code. `rdm review start --on <target>` writes it. The frontmatter has everything but the summary, which is the body.

## Example

```markdown projects/demo/reviews/2026-03-14-0930-a1b2.md
---
id: 2026-03-14-0930-a1b2
author: alex
target:
  kind: task
  slug: fix-login
state: submitted
verdict: request-changes
created: 2026-03-14T09:30:00Z
submitted: 2026-03-14T09:45:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Say how many wrong passwords lock the account.
---

One question before this can start.
```

```console
$ rdm review show 2026-03-14-0930-a1b2
# Review 2026-03-14-0930-a1b2
Target: task/fix-login
State: submitted
…
### Comment 1 — open …
Say how many wrong passwords lock the account.
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `id` | Yes | Text | The id of the review, which is the name of its file |
| `author` | Yes | Text | Who wrote it: `--author`, else `RDM_REVIEW_AUTHOR`, else `USER` |
| `target` | Yes | A mapping | What is reviewed. See [targets](#targets) |
| `state` | Yes | `draft`, `submitted`, `addressed`, `dismissed` | See [statuses](statuses.md#reviews-and-runs) |
| `verdict` | No | `approve`, `request-changes`, `comment` | The judgment, given when the review is submitted |
| `created` | Yes | A time | When it was started |
| `submitted` | No | A time | When it was submitted |
| `created_commit` | No | A git commit | The commit of the plan repo when the review was started. The comments are about the documents as they were there |
| `implements` | No | A [reference](reference-fields.md) to a plan or a roadmap | The plan the reviewed code was written against, or [the roadmap it belongs to](../review/change-reviews.md#a-roadmap-instead). Only with a `change` |
| `change_branch` | No | A branch | The branch that was checked out where the review was started. Only with a `change` |
| `follows` | No | The id of a review | See [follow-ups](#follow-ups) |
| `rechecked` | No | A list of `rdm:review/<id>#c<n>` | See [follow-ups](#follow-ups) |
| `guidance` | No | A mapping | See [guidance](#guidance) |
| `comments` | Yes, also when empty: `[]` | A list of [comments](review-comments.md) | What the reviewer said about single places |
| `comments.status` | In each comment | `open`, `addressed`, `wont-fix` | What became of the comment |

## Targets

| `kind` | Other fields of `target` | `--on` |
|---|---|---|
| `roadmap` | `roadmap` | `roadmap/<roadmap>` |
| `phase` | `roadmap`, `stem` | `phase/<roadmap>/<phase>` |
| `task` | `slug` | `task/<task>` |
| `plan` | `slug` | `plan/<plan>` |
| `change` | `head`, and `base` if it is known | `change/<revision>` |

The first four name a document. It has to exist when the review is started, and not later.

A `change` is code: the commits from `base` to `head` in the project's source repository. Both are full commits of 40 lower-case characters, whatever revision was given. A file with another form is refused. `base` says what the change was compared with, and is not part of the reference. [Change reviews](../review/change-reviews.md) describes how the two are found.

```yaml
target:
  kind: change
  head: 1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e
  base: 9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a
```

## Follow-ups

A review of a `change` can follow an earlier one, and then covers only the commits since. Its `base` is the `head` of the earlier review, and `follows` is the id of that one. `rechecked` names the comments that held an earlier review back and that this one checked again.

Both fields are written once, when the review is started. [Follow-ups](../review/follow-ups.md) has the rules for `follows`, and [gating comments](../review/gating-comments.md#checking-again) those for `rechecked`.

## Guidance

`guidance` records which of the project's [guidance documents](../review/guidance-documents.md) the review was judged by. `rdm review start --guidance` writes it once, for any kind of target.

```yaml
guidance:
  revision: 9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a
  documents:
  - docs/guidance/testing.md
```

| Field | Required | Values | Meaning |
|---|---|---|---|
| `revision` | Yes | A full git commit | The commit of the source repository the documents were read at |
| `documents` | Yes | A list of paths | The documents. An empty list says that none applied |

A review without `guidance` says that nothing was recorded.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `invalid stored change head "<text>": restore a full resolved commit SHA …` | The `head` or the `base` of a `change` in the file is no full commit | 1 |
| `review '<id>' is not a draft …` | A comment is added to a review that was submitted, or that one is submitted or deleted. `rdm review delete --force` deletes any | 1 |
| `review '<id>' has no comments and no summary …` | An empty review is submitted | 1 |
| `review '<id>' has <n> open comment(s) …` | It is set to `addressed` with comments still open | 1 |
