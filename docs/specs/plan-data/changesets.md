# Changesets

A changeset is the record of what one [session](sessions.md) has written to the plan repo and not yet committed. `rdm commit`, `rdm status` and `rdm discard` [act on it](commit-and-discard.md). A path that was written is never lost from the record while another command writes or cleans up.

## What is recorded

When a command has written its files, it adds a line to the journal of its session:

```console
$ rdm task update fix-login --tags bug --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ tail -n 1 plans/.git/rdm/changesets/example.jsonl
{"paths":[{"path":"projects/demo/tasks/fix-login.md","kind":"write","digest":"…"}]}
```

| Key | Holds |
|---|---|
| `path` | The file, from the root of the plan repo |
| `kind` | `write` or `delete` |
| `digest` | The SHA-256 of the bytes that were written. Not there for a `delete`. A `write` from an older rdm may lack it |

The line has exactly the files that this command wrote or deleted, also one that was written with the text it had. A command that writes in two steps, such as `rdm init --default-project <project>`, adds two lines. One that fails or writes no file adds none.

A commit adds a line too. It repeats, under `landed`, the entries that are now in git:

```console
$ rdm commit -m "Tag the login task"
Committed 1 file(s).
…
$ tail -n 1 plans/.git/rdm/changesets/example.jsonl
{"landed":[{"path":"projects/demo/tasks/fix-login.md","kind":"write","digest":"…"}]}
```

The changeset is what follows from all lines in order. The last entry of a path counts. A `landed` entry takes the path out only if it equals that last entry, so what was written since stays in.

A line that rdm cannot read is skipped.

## Where

The state of sessions is in the git directory of the plan repo:

```text
<git directory>/rdm/
├── leases/<process>.lease
├── changesets/<id>.jsonl
├── changesets/journal.lock
└── tree.lock
```

So it is never committed, and `rdm status` does not show it. Two worktrees of one plan repo have different git directories, and so separate changesets.

If the rdm in use was built without git support, the state is in `$XDG_STATE_HOME/rdm/sessions/<hash of the plan repo's path>/`, or under `~/.local/state` if that variable is not set.

The directories are made with the first lease or journal. Reading plan data needs none of them.

## Liveness

`rdm session list` says of each changeset whether its session still runs, in JSON as `liveness`:

| Value | Meaning |
|---|---|
| `current` | It is the session of this command |
| `live` | The process of its lease is running |
| `unleased` | It has no lease, so nothing is known. That is so for every session that a variable names |
| `orphaned` | The process of its lease has ended |

The text output marks only the last two. A changeset whose work is all committed is not listed.

## Clean-up

| What | Goes when |
|---|---|
| A lease whose process has ended | `rdm session gc` runs, or a new lease is made. A command that looks for a lease also removes those it passes |
| A journal of which everything is committed | `rdm session gc` runs in another session, and no running process has a lease on it |
| A journal that still holds something | Only with `rdm session discard <id> --force`. Its files stay on disk, and belong to no changeset from then on, unless another session wrote them too |

`rdm session gc` looks at up to 64 leases at a time. It removes no lease when it cannot see which processes run.

```console
$ RDM_SESSION=other rdm session gc
Removed 0 stale lease(s).
Removed 1 fully-committed changeset journal(s).
```

## What always holds

- A command that writes, a commit and a discard take turns on one plan repo. Each waits up to 30 seconds for the one before it. [Then it is refused](commit-and-discard.md#refusals).
- Journals are only added to, except when one is cleaned up. The two exclude each other: a clean-up that finds a writer at work leaves the journal alone, and a writer waits for a clean-up to end, for up to 10 seconds.
- A process that is killed blocks nobody.
- What was written during a clean-up or a `rdm session discard` stays recorded.

This holds for every rdm on the machine, and not for a program that changes the journal files by itself.

## When state cannot be kept

No command that reads or writes plan data fails because of session state. A lease that cannot be read is removed, and the search goes on. If no state can be written, what a command wrote belongs to no changeset, and `rdm commit --all` commits it. Only `rdm session` can be refused then: `adopt` and `discard` when the state cannot be written, and `list`, `journal` and `discard` when it cannot be read.
