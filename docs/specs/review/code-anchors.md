# Code anchors

A comment in the review of a [change](change-reviews.md) is about a passage of a source file, a whole file, a plan document, or the whole change. A passage has to be in lines that the change touches, and rdm looks it up when the comment is added. [Review comments](../plan-data/review-comments.md#anchors) says what is stored.

## Quoting changed code

`--path <path> --quote <text>` names the file from the root of the repository, and the passage as it is in the file, with its line ends and indentation. rdm reads the file at the `head` of the change, so uncommitted edits do not matter.

```console
$ cd code__worktrees/task-fix-login
$ id=$(rdm review start --on change/HEAD --no-edit --format json | jq -r .id)
$ rdm review comment $id --path src/login.rs --quote "self.failures >= 5" --body "Test this." --no-edit
Added comment 1 to review '<id>'
```

When the text is there more than once, `--occurrence <n>` or `--near-line <n>` picks one, [as in a document](document-anchors.md#repeated-quotes).

## What can be quoted

- **A passage that shares a line with a change.** It may go beyond the changed lines. When one of several equal passages is picked, that one has to touch the change.
- **A text file in UTF-8.** git's word counts for whether a file is binary. A directory or a submodule cannot be quoted.
- **A path without `@` and `#`,** because a link cannot hold them.

Line numbers are no way to point at code: `--line` is refused.

```console
$ rdm review comment $id --path src/login.rs --quote "struct Login" --body "Rename it." --no-edit
error: the quote lands on src/login.rs lines 1-1, which <sha>..<sha> does not touch — quote text inside a changed hunk (nearest: lines 5-5), or omit `path`/`quote` for a whole-change comment
# exit 1
```

## Permalinks

`rdm review show` prints a link under a comment with a passage, and gives it as `source_link` in JSON. It names the file at the `head` of the change with its lines, so it leads to what the reviewer saw. It comes from the review alone, and is printed also where the source repository cannot be read. [`rdm link resolve`](../plan-data/link-resolution.md) prints the code.

```console
$ rdm review show $id --format json | jq -r '.comments[0].source_link'
rdm:src/src/login.rs@<sha>#L5
```

## Comments without a passage

| Flags | The comment is about |
|---|---|
| `--intended-path <path>` | The file as a whole |
| `--document <item>` | A roadmap, phase, task or plan, such as the plan that the change implements. It has to exist |
| None | The change |

`--anchor-state <reason>` says that a passage was meant and why it is missing, with or without `--intended-path`.

## When an anchor fails

A passage that cannot be found refuses the comment. With `--on-anchor-failure whole-document` the comment is stored without it:

- `anchor_state` holds [the reason](../plan-data/review-comments.md#why-an-anchor-is-missing);
- `intended_path` holds the path, if a link can hold it;
- the refusal is a warning, on stderr or in the JSON, and the command succeeds.

```console
$ rdm review comment $id --path src/login.rs --quote "struct Login" --body "Rename it." --on-anchor-failure whole-document --no-edit --format json | jq -c .output,.warnings[0].code
{"anchor_state":"outside-hunk","anchored":false,"comment_id":2,"intended_path":"src/login.rs","review_id":"<id>"}
"reviews.anchor-refused"
```

When the passage is found, the JSON has no warnings and is what `output` holds here, with `anchored` as `true`.

What is no failure of the anchor is refused with either setting, such as a `--quote` without its `--path`, or a source repository that cannot be found.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| ``quote … not found …`` | The passage is not in the file | 1 |
| `quote … occurs <n> times …` | It is there more than once, and none was picked | 1 |
| `` `occurrence` <n> is out of range … `` | There are fewer | 1 |
| `the quote lands on <path> lines <lines>, which <sha>..<sha> does not touch …` | The passage is outside the change | 1 |
| `'<path>' is not touched by <sha>..<sha> …` | The change does not touch the file, or git takes it for binary | 1 |
| `'<path>' does not exist at <sha> …` | There is no such file at the `head` | 1 |
| `'<path>' is a directory at <sha> …` | It is no file. The same for a submodule | 1 |
| `source path '<path>' contains '@' …` | A link cannot hold the path. The same for `#` | 1 |
| ``… does not contain the reviewed commit <sha> …`` | The source repository does not have the `head`, as when the branch was not fetched | 1 |
| `` `quote` on a change review needs `path` … `` | There is no `--path` | 1 |
| `` `line` only applies to a review of a plan-repo document … `` | A line was given | 1 |
| `review target not found: <item>` | There is no such roadmap, task or plan for `--document`. A phase gives `document not found: …` | 1 |
| `'change/<rev>' names a change, not a plan-repo document …` | `--document` names a change | 1 |
| `a comment about a plan-repo document is a whole-document comment …` | `--document` has an `--anchor-state` other than `whole-document` | 1 |

These flags exclude each other, and exit with 2: `--anchor-state` or `--intended-path` with `--quote`, `--document` with `--path`, `--quote` or `--intended-path`, and `--path` without `--quote`.
