# Reference fields

Some frontmatter fields name another document. rdm writes them as [`rdm:` links](links.md), and also reads the shorter spelling without `rdm:` that a person may write.

## Fields

| Field | In | Names | Short spelling |
|---|---|---|---|
| `phases` | Roadmap | The phases of the roadmap: `rdm:phase/auth/design` | `design` |
| `dependencies` | Roadmap | The roadmaps to finish first: `rdm:roadmap/accounts` | `accounts` |
| `implements` | Plan | One phase or task: `rdm:task/fix-login` | `task/fix-login` |
| `supersedes` | Plan | An earlier plan: `rdm:plan/first-try` | `plan/first-try` |
| `implements` | Review of a change | A plan: `rdm:plan/first-try`, or a roadmap: `rdm:roadmap/auth` | `plan/first-try` |
| `document` | Comment of a change review | A roadmap, phase, task or plan | `task/fix-login` |

A list can mix both spellings. Its order is kept.

The `target` of a review and the `roadmap`, `task` and `unit` of a run hold plain names, and never a link. The `rechecked` list of a review holds only links.

## What is checked

Whether the named document exists is checked when a command sets the field, and not when a file is read. A document that names something deleted or renamed still loads, so removing one document never makes another unreadable. In a roadmap, an entry that names nothing is kept, and still has an effect:

- A dependency on a roadmap that does not exist blocks `rdm next`.
- An entry of `phases` without a file stops [`rdm roadmap split`](phase-identity.md#splitting-a-roadmap).

A value of `implements`, `supersedes` or `document` that is no reference at all, such as `nonsense`, makes the file unreadable.

[`rdm link check`](link-resolution.md#checking) does not check these fields.

## Migrating

Reading a file never changes it. A short spelling becomes a link the next time rdm writes the document. `rdm migrate links` does this at once for `phases`, `dependencies`, `supersedes` and both `implements` fields, in every project and in archived roadmaps too.

```markdown projects/demo/plans/first-try.md
---
project: demo
plan: first-try
title: First try
implements: 'task/fix-login'   # by hand
status: draft
created: 2026-03-14
updated: 2026-03-14
---
```

```console
$ rdm migrate links --dry-run
Would rewrite 1 document(s):
projects/demo/plans/first-try.md (implements)
$ rdm migrate links
Rewrote 1 document(s):
projects/demo/plans/first-try.md (implements)
$ grep implements plans/projects/demo/plans/first-try.md
implements: 'rdm:task/fix-login'   # by hand
$ rdm migrate links
No bare references to migrate.
```

Only the entries change. Quotes, YAML tags, comments, the order of the keys, unknown keys, line ends and the body stay as they are. An entry with a character that YAML cannot hold as it is, such as a line feed, is written in double quotes with escapes.

`--dry-run` changes nothing. A respelled roadmap can [raise the minimum version](repo-requirements.md#when-rdm-raises-it) of the plan repo.

## What is left as written

A second run changes nothing, because it leaves:

- what is a link already;
- what no link can spell, such as a phase name with a `/`;
- an empty field;
- an entry whose value YAML shares with another place, because a change would reach that place too.

The last kind is listed by every run, with the reason, to be changed by hand:

| Reason | In JSON | The entry |
|---|---|---|
| `anchored` | `anchored` | Has a YAML anchor, or is in a list that has one |
| `aliased` | `alias` | Is an alias of an anchor |
| `multi-line block scalar` | `multi-line-block` | Is a block of more than one line. It is not shared, but cannot be changed in place |

## JSON

`rdm migrate links --format json` prints an object with:

| Key | Holds |
|---|---|
| `dry_run` | Whether nothing was written |
| `documents` | Each changed document: `path`, `project`, `kind`, `id` and `fields` |
| `skipped` | Each entry left to be changed by hand: `path`, `project`, `kind`, `id`, `field`, `value` and `reason` |
| `min_rdm_version` | The minimum version that was set, or `null` |

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `refused to write the roadmap: … rdm.toml is not valid TOML …` | A roadmap would change, and rdm cannot read `rdm.toml` to raise the minimum version. Nothing is written | 1 |
| `failed to parse frontmatter in <path>: …` | A roadmap, plan or review cannot be read. Nothing is written | 1 |
