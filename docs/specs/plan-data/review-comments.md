# Review comments

The `comments` of a [review file](review-file.md) hold what the reviewer said about single places. An anchor says which place, and is never moved when the document changes. `rdm review comment <id>` adds a comment to a draft.

## Example

```markdown projects/demo/reviews/2026-03-15-1000-c3d4.md
---
id: 2026-03-15-1000-c3d4
author: alex
target:
  kind: change
  head: 1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e
state: submitted
verdict: request-changes
created: 2026-03-15T10:00:00Z
submitted: 2026-03-15T10:20:00Z
comments:
- id: 1
  status: addressed
  applied_commit: 5e7a3b9c5e7a3b9c5e7a3b9c5e7a3b9c5e7a3b9c
  applied_commit_repo: source
  anchor:
    anchor_type: file-quote
    path: src/login.rs
    quote: self.failures > 5
    occurrence: 1
    start_line: 7
    end_line: 7
  gating: true
  body: The fifth failure should lock the account.
  reply: It does now.
- id: 2
  status: open
  anchor_state: path-missing
  intended_path: src/lock.rs
  body: Where is the lock taken off again?
---
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `id` | Yes | A whole number | The number of the comment in the review. `rdm:review/<id>#c<n>` links to it |
| `doc` | No | `{kind: phase, stem: <phase>}` | The phase the comment is about. Only in the review of a roadmap |
| `status` | Yes | `open`, `addressed`, `wont-fix` | What became of it |
| `applied_commit` | No | A git commit | The commit that did what the comment asked |
| `applied_commit_repo` | No | `source`, `plan` | The repository of that commit. Without it, the source repository for a `change`, else the plan repo |
| `anchor` | No | A mapping | The place. See [anchors](#anchors) |
| `anchor_state` | No | See [why an anchor is missing](#why-an-anchor-is-missing) | Why there is no `anchor` |
| `intended_path` | No | A path | The source file a comment without an anchor is about. Only with a `change` |
| `document` | No | A [reference](reference-fields.md) to a roadmap, phase, task or plan | The plan document the comment is about. Only with a `change`, and without an anchor |
| `gating` | No | `true` | The comment holds the change back until a later review checks it. Only with a `change` |
| `body` | Yes | Text | What the reviewer says, in markdown |
| `reply` | No | Text | The answer |

The target, the text and the anchor of a comment do not change once the review is submitted. `rdm review update` sets the `status`, the applied commit and the `reply`.

## Anchors

`anchor_type` says which other fields an anchor has. All of them are required.

| `anchor_type` | Fields | In a review of |
|---|---|---|
| `text-quote` | `quote`, `prefix`, `suffix` | A roadmap, phase, task or plan |
| `line-range` | `start_line`, `end_line`, `snippet` | A roadmap, phase, task or plan |
| `file-quote` | `path`, `quote`, `occurrence`, `start_line`, `end_line` | A `change` |

**`text-quote`** is a passage of the document's body as it was at the review's `created_commit`. `prefix` and `suffix` are the 32 characters before and after it, line feeds included, and tell equal passages apart. They are shorter at the start and the end of the body, and there may be `""`.

**`line-range`** is a run of lines of that body, counted from 1. Neither the frontmatter nor the empty line after it counts. `rdm task show <task> --at <created_commit> --numbered` prints the numbers. `snippet` is the text of the lines, without the last line feed. rdm fills it in.

**`file-quote`** is a passage of a source file at the `head` of the change. `occurrence` says which one of several equal passages it is, from 1. The file's own text beyond the quote is not stored, because the plan repo should hold no more of the code than the reviewer chose.

[Code anchors](../review/code-anchors.md) says which code can be quoted, and [drift](../review/drift.md) how rdm tells that a place has changed since.

`rdm review show` says of a comment on a document whether its place is still there. It is `resolved` while the quote is found in the document, and lines while the same numbers have the same text. It is `drifted` when that was so at the `created_commit` and is not any longer. So a line added above a `line-range` makes it `drifted`. It is `unresolved` when it was not so there either, or when there is no anchor that rdm can read. In a document that the `created_commit` does not have, an edited quote is `resolved` with its new text, while enough of the text around it is left. A stored text is shown, except the quote of an `unresolved` comment.

## Why an anchor is missing

rdm gives each comment without an `anchor` an `anchor_state`. A comment with an anchor has neither `anchor_state` nor `intended_path`. One with a `document` has `whole-document`, and no `intended_path`.

| `anchor_state` | Meaning |
|---|---|
| `whole-document` | The comment is about the whole document or file, on purpose. rdm writes this when no reason is given |
| `quote-not-found` | The quote is not in the document or file |
| `ambiguous` | The quote is there more than once, and none was chosen |
| `occurrence-out-of-range` | There are fewer occurrences than the chosen one |
| `outside-hunk` | The quote is in lines the change does not touch |
| `path-missing` | The path does not exist at the `head`, or is no path in the repository |
| `path-not-a-file` | The path is a directory or a submodule |
| `path-not-linkable` | The path has a `@` or a `#`, which a link cannot hold |
| `head-not-in-source` | The source repository does not have the `head` |
| `start-fallback` | The writer used the start of a longer passage |
| `line-out-of-range` | The lines go past the end of the document |

Without either field, the reason was not recorded. JSON reports it as `not-recorded`, and it does not mean `whole-document`.

## Unknown values

A newer rdm may write an `anchor_type` or an `anchor_state` that this one does not know. It keeps them with all their fields when it writes the review again, though the fields of such an anchor may change order. A `line-range` that makes no sense, such as one that ends before it starts, is kept in the same way.

A `text-quote` or `file-quote` without one of its fields is an error, and the review cannot be read.
