# Source repository

A review of a change, [guidance](guidance-selection.md), and a [status change that names its source](review-source.md#binding-a-status-change) read the project's source repository. rdm finds it from the directory the command runs in and from `source.repo` in [the project's file](../plan-data/project-file.md#fields).

## Where rdm looks

| The command runs in | `source.repo` is | rdm reads |
|---|---|---|
| A checkout of `source.repo` | Either | That checkout |
| Another git repository | A local directory | `source.repo` |
| Another git repository | An address | Nothing, and says so |
| No git repository | A local directory | `source.repo` |
| No git repository | An address | Nothing, and says so |
| A git repository | Not set | That repository |
| The plan repo | Not set | Nothing, and says so |
| No git repository | Not set | Nothing, and says so |

A checkout belongs to `source.repo`:

- when that is a local directory, if both are the same repository. A worktree of it belongs to it, and a clone does not;
- when it is an address, if `git remote get-url origin` prints the same one. A `/` or `.git` at the end makes no difference, but `git@…` and `https://…` are different. Where `url.<base>.insteadOf` is configured, git prints the address that it uses instead, and that one is compared.

The server and its web pages read `source.repo` as a local directory, and nothing else. There [some commits are not shown](../server/source-revisions.md).

`rdm link check` is stricter: it reads the checkout it runs in when that belongs to `source.repo`, and otherwise [skips what it cannot check](../plan-data/link-resolution.md#checking). [Why the two differ](../../decisions/change-reviews-read-the-configured-source.md) is a decision.

## Linked worktrees

In a worktree, `HEAD` and the branch are those of the worktree, not of the main checkout. When rdm reads `source.repo` from elsewhere, `HEAD` is that of the main checkout.

```console
$ cd code__worktrees/task-fix-login
$ [ "$(rdm guidance list --at HEAD --format json | jq -r .revision)" = "$(git rev-parse task/fix-login)" ]
$ cd ../..
$ [ "$(rdm guidance list --at HEAD --format json | jq -r .revision)" = "$(git -C code rev-parse main)" ]
```

## What is never written

Finding and reading the source repository changes no file, commit or branch in it, and nothing that is staged. git may refresh its index file meanwhile, as `git status` does. rdm reads commits, so edits that are not committed do not show in a review or in guidance. Two things do write there:

- [`rdm worktree`](worktrees.md) adds and removes worktrees and branches, when it is told to.
- Submitting a change review adds a ref that [keeps its commits](change-reviews.md#kept-commits).

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `the current directory is inside a git checkout, but not project '<project>''s configured source repo …` | The command runs in another repository, and `source.repo` is an address | 1 |
| `not inside a git checkout, and … (<address>) is not a local directory …` | It runs in no repository, and `source.repo` is an address, or a directory that is not there | 1 |
| `not inside a git checkout, and project '<project>' configures no source repo …` | It runs in no repository, and `source.repo` is not set | 1 |
| `the current directory is the plan repo, not a source checkout …` | It runs in the plan repo, and `source.repo` is not set | 1 |

A review can still be [read without its source](drift.md#reading-without-the-source).
