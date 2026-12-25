# Storage

Plan data is files, which rdm reads and writes through a store. The changes of an operation reach the disk together, or not at all. [Storage and locks](../../standards/storage.md) has the rules that code follows for this.

## Staging

| Step | What happens | Who sees the change |
|---|---|---|
| Write | The operation hands over a document. It is kept in memory | The operation, and those it calls |
| Flush | When the operation succeeds, its changes are written to the disk | Everybody who reads the plan repo |
| Record | The paths are added to the [changeset](../plan-data/changesets.md) of the session | `rdm status` |
| Commit | [`rdm commit`](../plan-data/commit-and-discard.md#commit), or a server with `--autocommit`, makes a git commit | git |

When a command says that a change is staged, it is past the third step.

- **An operation reads its own changes** before they are on the disk.
- **A flush changes all files or none.** If one cannot be written, those before it are put back. Each file is replaced in one step, so a reader finds the old text or the new one. A process that is killed in the middle can leave some files changed.
- **A flush is refused when a file has changed** since the operation first looked at it. [Refusals](../plan-data/commit-and-discard.md#refusals) has the message.
- **When an operation fails,** what it staged is dropped.

## The three stores

| Store | Keeps plan data in | Used by |
|---|---|---|
| Git, `rdm-store-git` | The files of a git repository. It adds commits, history, merges and remotes | `rdm` and `rdm serve` |
| File, `rdm-store-fs` | The files of a directory | An rdm that was built [without git](components.md#optional-features), and `rdm serve` over a directory that is no git repository |
| Memory, in `rdm-kernel` | Memory | Tests |

They behave alike in staging, reading and deleting. What needs history or remotes is refused without git. The git store writes files by means of the file store, so what is said here of files holds for both.

Another store can be added as a crate of its own. No feature has to change for it.

## Git

rdm makes commits and reads most git objects by itself. It runs the program `git`, which has to be on the `PATH`, among others:

- to clone, fetch, push and merge;
- to add, list and remove worktrees;
- to list the commits that changed a file;
- to compare two revisions of a source repository.

[A decision](../../decisions/git-command-for-remotes-and-merges.md) says why. rdm runs `git` so that it opens no editor and does not ask for a password in the terminal. When git needs a password that it cannot find, it fails, and rdm passes on what it said.

## What is not plan data

| What | Where | Goes through a store |
|---|---|---|
| Sessions, changesets and locks | [The git directory](../plan-data/changesets.md#where) of the plan repo. It is never committed | No |
| The user's configuration | [The global file](../plan-data/configuration.md#files) | No |
| Agent sessions | [The user's state directory](../agents/list.md#what-is-recorded), with a lock of its own | No |
| `rdm.toml` | The plan repo | A change does. A command also reads it before there is a store, to find out how to open one |
| Source repositories | Where the project says | No. [Reading one](../review/source-repository.md#what-is-never-written) changes nothing in it |
