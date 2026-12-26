# Repository requests

An extension can read the source code that a project is about, look at its worktrees, and reach files of the plan repo that are no documents. Use these requests and not `git` in the current directory: a server runs somewhere else than the person who asks.

## The source repository

Each request takes `role`, which says which repository is meant:

| `role` | Repository |
|---|---|
| `source` | The one of the project, [as rdm finds it](../review/source-repository.md#where-rdm-looks). The project is the property `project` of the input, or that of the address |
| `checkout` | The one in which the command was started. A server has none. A linked worktree is a checkout of its own |

What there is:

| Method | `params` beside `role` | `result` |
|---|---|---|
| `host/repo-attached` | `facet`: `changes` for the requests of this section, `worktrees` for those of the next | Whether they can be used |
| `host/repo-location` | | [`ok`](values.md#a-result-that-can-fail) with `path` and `git_checkout`: whether it is a git repository at all. `err` says why there is none. Or `null` |
| `host/repo-distinct-error` | | Why rdm offers no worktrees of it, for example because it is the plan repo, or `null` |
| `host/repo-item` | | `ok` with the plan item that the checkout is a worktree for, `err`, or `null` if it is for none |

Reading at a revision, which can be anything that git understands:

| Method | `params` beside `role` | `result` |
|---|---|---|
| `host/repo-rev-parse` | `rev` | The full id of the commit, or `null` |
| `host/repo-read` | `rev`, `path` | [What is there](values.md#repositories-and-files) |
| `host/repo-list` | `rev`, `dir`: `""` for the whole repository | [All files](values.md#repositories-and-files) below the directory |
| `host/repo-read-object` | `id`: from `host/repo-list` | As `host/repo-read`. An id that is no file's is an error. Needed only for a file whose name is not UTF-8 |
| `host/repo-diff` | `base`, `head`, `path` | The diff of one file without context lines, or `null` if there is none |
| `host/repo-history` | `rev`, `days`: a whole number | [What the commits before the revision changed](#the-commits-before-a-revision) |
| `host/repo-merge-base` | `a`, `b` | The common ancestor, or `null` |
| `host/repo-current-branch` | | The branch, or `null` |
| `host/repo-reachable` | `commit`: a full id | Whether a branch, one of a remote too, a tag or `HEAD` contains it |

A revision that does not exist is no error: the result is `null`, or says so.

## The commits before a revision

`host/repo-history` names each commit that `rev` leads to, `rev` included, and [the paths it changed](values.md#repositories-and-files). One commit gives one answer, on any machine and on any day. Only a shallow clone can differ, and only where a commit has a wrong date.

**Which commits.** Those whose committer date is at most `days` days, of 24 hours each, before that of `rev`. Only the date of a commit itself counts, not that of one between it and `rev`. One that is dated later than `rev` is in the answer. A commit that changed no path is left out.

**Which paths.** Those at which the commit differs from every parent, in what is there, in its content or in its mode:

- What a merge brings in counts at the commit that made the change. What was changed while merging counts at the merge.
- The first commit of a repository changed all its files.
- A renamed file is two paths, the old and the new one. A deleted file's path is there too.

**A part of the history that is not there.** A shallow clone lacks the parents of some commits. If one of these commits is in the answer, there is none, and the result says `incomplete`. If all are older, the result is as if none were missing. That is right unless a missing commit is dated in the window although one made on it is dated before the window, which only a wrong clock causes.

The answer grows with the history: a large `days` names every path of every commit.

## Revisions that a request names

A client of a server may call your operation, and a repository holds commits that were not meant to be shared, such as a stash. The built-in operations [answer as if these did not exist](../server/source-revisions.md). The host does not do it for you. An operation that reads a revision a client may have written does the same with these steps:

1. **Take only a simple form:** a name or an id with nothing but `~`, `^` and digits after it. A name has no `:`, `..` or `@{` in it. Refuse any other expression before you ask the repository. `stash^{/text}` finds a commit by its message, so whether there is a result tells what the message says.
2. **Check the start.** Resolve the name or the id without its steps, and ask `host/repo-reachable` about that commit. `stash~1` can be a commit that a branch has, so a check of the result comes too late.
3. **Answer as for a revision that is not there,** in the same words, when nothing leads to the start.
4. **Only then walk the steps,** from the id of the start.

This holds for a revision in the input, and also for one that a document or the configuration records, since a client may have written it.

An operation that has to work on such commits at the command line can leave the steps out there. It does so only when the call context has no [`adapter.access`](call-context.md#calls-for-somebody-else).

## Worktrees

These need the facet `worktrees`, which a server does not have. `checkout` is the path of a checkout of the repository. All but the first two take it, beside `role`:

| Method | More `params` | `result` |
|---|---|---|
| `host/worktree-list` | | A list of `key`, `branch` and `path`: the worktrees that [belong to plan items](../lane/README.md) |
| `host/worktree-canonical-path` | `path` | The path without symbolic links |
| `host/worktree-status` | | What `git status --porcelain` prints |
| `host/worktree-branch` | | The branch, or `null` |
| `host/worktree-head` | | The id of the current commit |
| `host/worktree-resolve-commit` | `rev` | The full id. A revision that does not exist is an error |
| `host/worktree-is-ancestor` | `ancestor`, `descendant` | Whether it is one |
| `host/worktree-merge-base` | `a`, `b` | The common ancestor |
| `host/worktree-changed-paths` | `base`, `head` | A list of paths |
| `host/worktree-diff` | `base`, `head` | The diff |
| `host/worktree-common-dir` | | The path of the shared git directory |

## Paths of the plan repo

These work with files, whether they are documents or not. A `path` begins at the root of the plan repo, such as `projects/demo/notes.txt`, and has no `..`.

| Method | `params` | `result` |
|---|---|---|
| `host/read-path` | `path` | The text |
| `host/path-exists` | `path` | Whether there is a file or a directory |
| `host/list-dir` | `path` | A list of `name` and `kind`, which is `file` or `dir`. Empty if there is no such directory |
| `host/write-path` | `path`, `content` | `null` |
| `host/delete-path` | `path` | `null` |
| `host/head` | `{}` | The id of the current commit |
| `host/resolve-revision` | `rev` | Its full id, or `null` |
| `host/read-path-at` | `path`, `rev` | The text at that revision |
| `host/path-revisions` | `path` | A list of `sha`, `committed_at` and `summary`, oldest first |
| `host/plan-location` | `{}` | `path` and `git_checkout` of the plan repo |

Writes are part of [the operation's change](changesets.md) as others are. Events are sent for documents only, and nothing checks what is written to another file. So write only files of your own, and read a document [by its name](document-requests.md#documents).

## Refusals

| Code | Cause |
|---|---|
| `host.no-repository` | The repository or the facet is not there. `data` has its `role` and `facet`. `host/repo-attached` says it before |
| `host.kernel` with the error `git` | A revision, a commit or a checkout in a worktree request does not exist |
| `host.kernel` with the error `io` | There is no such file |
| `host.kernel` with the error `write-refused` | The file is a document, and [an extension](events.md) or [a field](contributed-fields.md#writing) refused it. Or an event is handled or a part of a page is filled, when no file can be written |
| None, number `-32602` | The path is empty or absolute, or has a `\` or a part that is `.` or `..` |

Without a source repository, tell the user what to do, for example `run this in the source repository of the project`.
