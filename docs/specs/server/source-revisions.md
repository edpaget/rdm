# Source revisions

Several operations read a commit of the project's [source repository](item-fields.md#which-source-repository-is-read). A repository also holds commits that nothing leads to, no branch, remote-tracking branch, tag or `HEAD`: a stash, and what a rebase or a deleted branch left behind. A client of the server is answered as if these did not exist. [Why](../../decisions/hidden-commits-are-answered-as-missing.md) is a decision.

## What a client may name

A revision has two parts:

1. **A start:** a branch, a tag, `HEAD` or another ref, or the id of a commit, long or short. It has to be in the history of a branch, a remote-tracking branch, a tag or `HEAD`. Otherwise the answer is that of a revision that is not there.
2. **Steps back from it,** if any: only `~`, `^` and digits, as in `main~2` or `v1^2`.

An expression of another form is refused, whatever the repository holds: `main^{commit}`, `:/text`, `main:docs`, `main@{1}`, `main..next`.

```console
$ git init -q -b main code && cd code
$ echo 'Refuse a locked account.' >login.md && git add . && git commit -q -m "Say what login refuses"
$ echo 'Not finished.' >>login.md && git stash -q && cd ..
$ rdm project update demo --source-repo "$PWD/code"
…
$ curl -s -X POST http://127.0.0.1:8400/ops/citation.list -H 'Content-Type: application/json' -d '{"project": "demo", "at": "stash"}' | jq -r '.status, .detail'
404
the revision `stash` is not in the history of the branches, tags and HEAD of <dir> — fetch it, or name another with `at`
$ curl -s -X POST http://127.0.0.1:8400/ops/citation.list -H 'Content-Type: application/json' -d '{"project": "demo", "at": "stash^{/WIP}"}' | jq -r '.status, .detail'
400
invalid change revision "stash^{/WIP}": write a branch, a tag, HEAD or a commit ID, with ~<n> or ^<n> after it to go back from there; a server takes no other form
```

Some inputs take less. `change/<revision>` has no `/` in it, and `rdm:src@<sha>` takes a commit id only.

## Where a revision is read

The rule holds for what the client names, and also for what a document or the configuration names in its place:

| Operation | What names the revision |
|---|---|
| `tour.show`, and [the page of a tour](tour.md) | `base` and `head`. Without `base`, [the project's source branch](#the-projects-source-branch) |
| `citation.list`, `citation.from`, `citation.to` | `at` |
| `guidance.list`, `guidance.show` | `at`, `base` and `head`, and the revision that the review of `at_review` was judged by. Without any of them, the project's source branch |
| `guidance.units` | `at`. Without it, the project's source branch |
| `review.start` | The revision in `on`, and `base`. Without `base`, and when the review follows no other, the project's source branch |
| `review.comment` with `quote` or `intended_path` | The `head` and the `base` of the review |
| `review.add-comment` with `anchor` or `intended_path`, `review.edit-comment` with `anchor`, and [their addresses](reviews.md#routes) | The same |
| `review.update`, `review.edit-comment` and its address | `applied_commit`, when it is looked up in the source repository |
| `link.annotations`, `link.backlinks`, and [the page of annotations](annotations.md) | The revision in the target |

For `guidance.list` and `guidance.show`, `base` and `head` are of no use here: when both are there, the answer is still 409, because a server [cannot list the files](../review/guidance-selection.md#errors) between them.

`link.annotations` and `link.backlinks` also look at the revisions of the links and comments that they compare with the target. One that is not there, or has a form that a client may not use, refuses nothing. It only matches no revision that the target names. Where the text alone could tell whether an entry fits the lines or the heading, [the entry is listed](../plan-data/code-annotations.md#lines-and-headings).

## The project's source branch

This is the [default branch](../plan-data/configuration.md#keys) of the project. It is read when the call names no revision to start from. When it is not there, or nothing leads to it, each operation refuses with a status of its own:

| Operation | Status |
|---|---|
| `tour.show` and its page | 409 |
| `guidance.list`, `guidance.show`, `guidance.units` | 404 |
| `review.start` | 400 |

The setting can also hold an expression, such as `main^{commit}`. That works at the command line. A server answers it with 400, as if the client had written it, and does not say that it comes from the project. `rdm project update <project> --source-branch <branch>` changes it.

## Reviews of such a commit

A [review of a change](../review/change-reviews.md) can be of a commit that nothing leads to: it was started at the command line, or the commit was rebased away later. Over the server:

- it can be shown, submitted and closed, and the answer still says where its comments stand;
- it can get comments that name no place in its files, such as one on the whole change;
- no comment can get a place in its files, whether it is new or changed;
- no other review of the commit can be started.

## To show one after all

Make a branch at the commit, in the source repository: `git branch keep <sha>`. From then on it is like any other.

The command line needs that only for a tour and for citations, which [refuse such a commit](../plan-data/citations.md#which-files-are-read) there too, and say so. The other commands read it. The command line also takes forms of a revision that a server refuses, such as `main^{commit}`.

How long an answer takes is not evened out: it can differ between a commit that is hidden and one that is missing.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 400 | `invalid change revision "<rev>": write a branch, a tag, HEAD or a commit ID, …` | It has a form that a client may not use |
| 400 | `` `applied_commit` '<rev>' does not resolve to a commit … `` | The commit is not there, or nothing leads to it. Here this is a wrong input |
| 404 | `` the revision `<rev>` is not in the history of the branches, tags and HEAD of … ``, `` the `at` revision `<rev>` … `` | The same, in the other operations but those of links |
| 404 | `'<rev>' does not name a commit in the source repository …` | The same, for a link or its target |

A 404 has the same words whether the commit is hidden or missing.
