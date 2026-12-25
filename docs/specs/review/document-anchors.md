# Document anchors

A comment on a roadmap, phase, task or plan is about a passage, some lines, or the whole document. rdm looks the place up when the comment is added, and refuses one it cannot find, unless it is [told not to](#whole-document-comments). [Review comments](../plan-data/review-comments.md#anchors) says what it stores, and [drift](drift.md) how it finds the place again.

A place is looked up in the text the document had at the commit named as `Created commit` in the review. That was the last commit of the plan repo when the review was started. An edit that is not committed is not seen, and a later one changes nothing. A document that this commit does not have is read as it stands now.

## Quoting

`--quote <text>` is the passage, exactly as it is in the document, with its line ends. One word is enough, and it can run over several lines.

```console
$ rdm task update fix-login --body $'Lock the account.\nTell the user.\nLock the account.' --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm commit -m "Say who is told"
…
$ id=$(rdm review start --on task/fix-login --no-edit --format json | jq -r .id)
$ rdm review comment $id --quote "Tell the user." --body "How?" --no-edit
Added comment 1 to review '<id>'
$ rdm review comment $id --quote "Tell a user." --body "How?" --no-edit
error: quote "Tell a user." not found in the document as of the review's created commit (<sha>) — the document may have changed since the review started; …
# exit 1
```

## Repeated quotes

When the text is there more than once, the message lists each occurrence. `--occurrence <n>` picks one, counted from 1. `--near-line <n>` picks the one nearest to a line.

```console
$ rdm review comment $id --quote "Lock the account." --body "For how long?" --no-edit
error: quote "Lock the account." occurs 2 times in the document as of the review's created commit (<sha>) — pass `occurrence` (1-based) or `near_line` to pick one:
  1: …[Lock the account.] Tell the user. …
  2: … Tell the user. [Lock the account.] …
# exit 1
$ rdm review comment $id --quote "Lock the account." --occurrence 2 --body "For how long?" --no-edit
Added comment 2 to review '<id>'
```

## Lines

`--line <n>` or `--line <first>-<last>` is a run of lines of the text, counted from 1. `rdm task show <task> --at <commit> --numbered` prints the numbers, and `roadmap show`, `phase show` and `plan show` do the same.

```console
$ rdm review comment $id --line 1-2 --body "In this order?" --no-edit
Added comment 3 to review '<id>'
```

## Phases of a roadmap

In the review of a roadmap, `--doc phase/<phase>` says that the comment is about that phase. A quote or a line is then one of the phase. Without `--doc`, it is one of the roadmap's own text, and those of its phases are not searched.

```console
$ rdm phase update design --roadmap auth --body "Draw the screens." --no-edit
Updated 'design' → not-started
$ rdm commit -m "Describe the design"
…
$ id=$(rdm review start --on roadmap/auth --no-edit --format json | jq -r .id)
$ rdm review comment $id --doc phase/design --quote "the screens" --body "Which?" --no-edit
Added comment 1 to review '<id>'
```

## Whole-document comments

A comment without `--quote` and `--line` is about the whole document.

With `--on-anchor-failure whole-document`, a place that cannot be found does not refuse the comment. rdm stores it for the whole document, or the phase of `--doc`, with [the reason](../plan-data/review-comments.md#why-an-anchor-is-missing) in `anchor_state`, and says so on stderr. A malformed line range or an unknown phase is refused all the same. `--anchor-state <reason>` gives such a reason for a comment that has no place.

```console
$ rdm review comment $id --line 9 --body "More?" --on-anchor-failure whole-document --no-edit
warning: anchor refused (line 9 out of range — …); stored whole-document
Added comment 2 to review '<id>'
Anchor state: line-out-of-range
```

## Refusals

| Message | Cause | Exit |
|---|---|---|
| ``quote … not found …`` | The passage is not in the document | 1 |
| `quote … occurs <n> times …` | It is there more than once, and none was picked | 1 |
| `` `occurrence` <n> is out of range … `` | There are fewer | 1 |
| `invalid line range: '<text>' …` | It is no number or range from 1 up | 1 |
| `line <n> out of range …` | The document has fewer lines | 1 |
| `phase not found: <phase>` | `--doc` names no phase of the roadmap | 1 |
| `invalid comment doc '<text>' …` | `--doc` is not of the form `phase/<phase>` | 1 |
| `'doc' can only be set on a roadmap review …` | `--doc` is given for another target | 1 |
| ``… only applies to a change review …`` | `--path`, `--intended-path` or `--document` is given. They are for [code](code-anchors.md) | 1 |

`--quote` with `--line`, `--occurrence` with `--near-line`, one of those two without `--quote`, and an unknown `--anchor-state` exit with 2.
