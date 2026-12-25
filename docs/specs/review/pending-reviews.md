# Pending reviews

An item with the status `needs-review` waits for a review. rdm records which branch and commit it was finished on, so that each checkout can list what waits there.

## What `needs-review` records

`rdm phase update` and `rdm task update` with `--status needs-review` set `review_sha` to the `HEAD` of the git repository the command runs in, and `review_branch` to its branch. Without a branch checked out, there is no `review_branch`, and outside a git repository neither. rdm does not check that it is the source repository. So run the command in the worktree of the item, or [name the worktree](review-source.md#binding-a-status-change). Any other status removes both.

## `rdm review pending`

It lists the phases and tasks that wait for a review in the checkout the command runs in:

| The item records | It is listed |
|---|---|
| A branch | When that branch is checked out, whatever its newest commit is |
| A branch, and no branch is checked out | When its commit is in the history of `HEAD`, or not in the repository |
| A commit without a branch | The same |
| Neither | Always |

Outside a git repository, every item with the status is listed.

```console
$ cd code__worktrees/task-fix-login
$ rdm task update fix-login --status needs-review --no-edit
Updated task 'fix-login' → status: needs-review, priority: medium
$ rdm review pending
Kind  Item       Title
task  fix-login  Fix login
$ (cd ../../code && rdm review pending)
No items pending review.
```

With `--format json` it is a list of `kind`, `identifier`, `project`, `title`, `branch` and `review_sha`.

## `rdm review restamp`

It records the `HEAD` of the checkout for the items that `rdm review pending` lists there, after a rebase or an amended commit. An item without a branch gets the one that is checked out.

```console
$ git commit -q --amend -m "Lock the account on the fifth failure"
$ rdm review restamp
Kind  Item       Head
task  fix-login  <sha>
$ rdm review restamp
Nothing to restamp.
```

It does not reach an item that is not listed, such as one whose branch was renamed. Setting `needs-review` again records the new branch.

Outside a git repository it changes nothing.

## Blocked items

`rdm review blocked` lists the `blocked` phases of the project with the reason that `--reason` gave. Blocked tasks are not in it. `rdm task list --status blocked` lists them.

```console
$ rdm phase update design --roadmap auth --status blocked --reason "No screens yet" --no-edit
Updated 'design' → blocked
$ rdm review blocked
Phase        Title   Reason
auth/design  Design  No screens yet
```
