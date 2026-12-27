# Phase file

`projects/<project>/roadmaps/<roadmap>/<phase>.md` holds one phase of a roadmap. `rdm phase create <phase> --roadmap <roadmap>` writes it. Its body is free text. [Authoring rules](../../../plugins/rdm/skills/roadmap/SKILL.md#authoring-rules) says what a good one has.

## Example

```markdown projects/demo/roadmaps/auth/tokens.md
---
phase: 3
title: Expire tokens
status: done
tags:
- security
completed: 2026-03-20
commit: 1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e
difficulty: moderate
model: medium
---

## Acceptance Criteria

- [x] A token older than a day is refused.
```

```console
$ rdm phase show tokens --roadmap auth
# Phase 3: Expire tokens
Stem: tokens
Status: done
…
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `phase` | Yes | A whole number, from 1 | The place of the phase in the roadmap. See [identity and order](phase-identity.md#identity-and-order) |
| `title` | Yes | Text | The title people read |
| `status` | Yes | `not-started`, `in-progress`, `needs-review`, `reviewed`, `done`, `blocked`, `wont-fix` | See [statuses](statuses.md) |
| `tags` | No | A list of text | Its [tags](tags.md) |
| `completed` | No | A date | When it became `done` or `wont-fix` |
| `commit` | No | A git commit | The source commit that completed it, from `--commit` |
| `review_sha` | No | A git commit | The source commit to review, recorded with `needs-review` |
| `review_branch` | No | A branch | The branch of that commit |
| `started_head` | No | A full git commit | Where the work on this phase began, so that a review covers only its commits. `--start-commit` sets it once |
| `difficulty` | No | `trivial`, `easy`, `moderate`, `hard` | How hard it is estimated to be |
| `model` | No | `small`, `medium`, `large`, `frontier` | The [tier of model](../lane/model-profiles.md#tiers) that should do the work |
| `blocked_reason` | No | Text | Why it is or was blocked, from `--reason` |
| `gate_override` | No | A mapping, described below | A recorded bypass of the `reviewed` gate |
| `worktrees_landed` | No | `<commit>..<commit>` | What landed with its branch: the main branch before, and after. This field and the next two are [the record of the landing](../review/landing.md#the-record), written by `rdm worktree land-record`. They describe the last one, and hold while `commit` is the second commit here |
| `worktrees_approved_by` | No | A review | The review that approved what landed |
| `worktrees_reviewed` | No | A list of `<review> <commit>..<commit>` | Each approving review of the phase, and the commits it read |

Setting `difficulty` also sets `model`: `trivial` and `easy` give `small`, `moderate` gives `medium`, and `hard` gives `large`. A model given with `--model` in the same command comes first. A model from before is kept if it is not the one that the previous difficulty gives. If it is the same, rdm cannot tell that somebody chose it, and replaces it.

## Gate override

A project can have rdm [refuse `reviewed`](../review/reviewed-gate.md) for a phase or task without an approved plan and review. `--override-gate "<reason>"` passes over that, and records who did it:

```yaml
gate_override:
  reason: "hotfix: the plan was filed later"
  actor: alex
  at: 2026-03-14
```

| Field | Required | Values | Meaning |
|---|---|---|---|
| `reason` | Yes | Text, not empty when set by a command | Why, as it was typed |
| `actor` | Yes | Text | `RDM_REVIEW_AUTHOR`, else `USER` |
| `at` | Yes | A date | When |

The block is there only while the status is `reviewed`. Any other status removes it, and so does a later `reviewed` that has the required plan and review. So an old one never allows a new `reviewed`.
