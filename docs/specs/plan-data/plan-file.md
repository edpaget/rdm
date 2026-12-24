# Plan file

`projects/<project>/plans/<plan>.md` holds an implementation plan: how one phase or task will be done. `rdm plan create <plan> --implements <item>` writes it. Its body is the plan.

A plan is a document of its own. It can be reviewed and changed without touching the phase or task, and a later plan can replace it while it stays readable.

## Example

```markdown projects/demo/plans/login-second-try.md
---
project: demo
plan: login-second-try
title: Check the lock first
implements: rdm:task/fix-login
supersedes: rdm:plan/login-first-try
status: draft
created: 2026-03-14
updated: 2026-03-15
---

Look the account up, refuse it when it is locked, then compare the password.
```

```console
$ rdm plan show login-second-try
# Check the lock first
Slug: login-second-try
Status: draft
Implements: rdm:task/fix-login
Supersedes: rdm:plan/login-first-try
Created: 2026-03-14
Updated: 2026-03-15
Look the account up, refuse it when it is locked, then compare the password.
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `project` | Yes | Text | The slug of the project |
| `plan` | Yes | Text | The slug of the plan, which is the name of its file |
| `title` | Yes | Text | The title people read |
| `implements` | Yes | One [reference](reference-fields.md) to a phase or a task | What the plan is for |
| `supersedes` | No | One [reference](reference-fields.md) to a plan | The earlier plan it replaces |
| `status` | Yes | `draft`, `approved`, `changes-requested`, `superseded` | Set by reviews and by later plans, [never by hand](statuses.md#plans) |
| `created` | Yes | A date | When it was created |
| `updated` | Yes | A date | When it was last changed |

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `'<item>' cannot be implemented by a plan …` | `--implements` names something else than a phase or a task | 1 |
| `plan target not found: <item> …` | The phase or task does not exist | 1 |
| `superseded plan not found: <plan> …` | The plan `--supersedes` names does not exist | 1 |
