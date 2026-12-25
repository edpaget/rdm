# Backlinks

`rdm backlinks <reference>` lists what references a document or a commit of the project. For a file it lists what [annotates](code-annotations.md) it.

## Targets

| Reference | Finds what references |
|---|---|
| `roadmap/<roadmap>`, `phase/<roadmap>/<phase>`, `task/<task>`, `plan/<plan>` | That document |
| `review/<id>` | The review, or any of its comments |
| `run/<id>` | The run |
| `src@<sha>` | A commit of the source repository |
| `src/<path>` | A file of the source repository. See [code annotations](code-annotations.md) |

`rdm:` in front changes nothing.

## Documents

```console
$ rdm plan create first-try --title "First try" --implements task/fix-login --body 'It fixes [the bug](rdm:task/fix-login).' --no-edit
…
$ rdm backlinks task/fix-login
Kind  Document        Where
plan  plan/first-try  body
plan  plan/first-try  implements
```

The list has:

| What | `Where` | In JSON |
|---|---|---|
| A link in the body of a document, or in the summary or a comment of a review, but not in a reply | `body` | Its place in that text as the bytes `range_start` to `range_end` |
| A plan or a review that names the document in `implements` | `implements` | `field` |
| A document with the link as the value of an [undeclared key](undeclared-keys.md), or inside that value | The key at the top level | `field` |
| The review of a change that was made for a plan of the document | `implements via rdm:plan/<plan>` | `field` is `implements`, and `via` is the link to the plan |

A document with several of these is listed once for each. Other fields that name a document do not count: the phases and dependencies of a roadmap, `supersedes`, the target of a review and what a run worked on. Links in `project.md` do not count either.

An undeclared key can hold several links in a list or a mapping. A value that has more text than the link is not one, and neither is a reference without `rdm:`. A key inside one of rdm's own fields does not count.

A phase is found by every way of [naming it](phase-identity.md#resolving-an-identifier). A document that does not exist has no error: the list shows what still references it. Only a phase asked for by a number that no phase has is refused.

Archived roadmaps are not searched.

## Commits

For a commit, the list has:

- the links `rdm:src@<sha>` in bodies, summaries and comments;
- the reviews that record it as `head`, `base` or `applied_commit`;
- the comments about the change as a whole, when it is the `head` of the review.

The commit is looked up in the project's source repository, so a short form finds what was written in full, and the other way round. The entries have the [form of code annotations](code-annotations.md#json).

## Refusals

Each exits with 1. [Code annotations](code-annotations.md#empty-or-refused) lists those for a file.

| Message | Cause |
|---|---|
| `invalid review target '<text>' …` | The reference has none of the forms above |
| `document not found: phase/<roadmap>/<n>` | No phase of the roadmap has that number |
| `a target is a whole document — use review/<id> …` | It names one comment of a review |
| `… is not a commit link …` | `src@` is followed by a branch, a tag or something else that is no commit |
| `'<sha>' does not name a commit in the source repository …` | The source repository does not have the commit |
| `no source repository (changes) is attached to this call …` | A commit was asked for, and the source repository cannot be read. Run the command in a checkout of it |
