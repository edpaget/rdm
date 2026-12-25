# Commit, status and discard

A command that changes plan data writes the files, and makes no git commit. `rdm commit` turns what a session wrote into one commit, `rdm status` shows it, and `rdm discard` takes it back. All three act on the [changeset](changesets.md) of the caller's own [session](sessions.md), and on everything only with `--all`.

## From a write to a commit

```mermaid
flowchart TD
    first["Session A writes task 1"] --> tree["Files of the plan repo"]
    second["Session B writes task 2"] --> tree
    first --> ownA["Changeset A: task 1"]
    second --> ownB["Changeset B: task 2"]
    ownA --> commitA{"rdm commit in A: is task 1 still what A wrote?"}
    commitA -->|"yes"| landed["A commit with task 1 alone"]
    commitA -->|"no"| refused["Refused, and nothing changes"]
    ownB --> discardB["rdm discard --force in B: task 2 is as in the last commit"]
    tree --> all["rdm commit --all: a commit with everything"]
```

Every read sees all files, whoever wrote them. Only commits, status and discards are limited to a session.

## Commit

| Command | What it commits |
|---|---|
| `rdm commit` | What this session wrote |
| `rdm commit --changeset <id>` | What the named session wrote, for example one that ended |
| `rdm commit --all` | Every changed file, of all sessions and of other programs, even one that git ignores |

`-m <message>` sets the message. Without it, the message names the files.

```console
$ rdm task update fix-login --tags bug --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ RDM_SESSION=other rdm task create slow-login --title "Slow login" --no-edit
Created task 'slow-login' in project 'demo'.
…
$ rdm commit -m "Tag the login task"
Committed 1 file(s).
  commit: <sha>
  changeset: example
  1 file(s) belong to other changesets and were left untouched …
```

When the changeset is empty, nothing is committed and the exit status is 0. If other files are changed, the output names them and says how to commit them:

```console
$ rdm commit
Nothing in this session's changeset to commit.
1 uncommitted path(s) belong to another changeset:
  projects/demo/tasks/slow-login.md
…
```

A changed file that belongs to no changeset was written by another program, or its record was discarded. `--all` commits it. When a command then writes the same file, the changeset of that command has all of it, the other program's change included. `--changeset` with an id that does not exist is taken as an empty changeset.

A file of the changeset that has since vanished from the disk is left out and named. It stays in the changeset.

## Status

`rdm status` lists what this session changed, as `added`, `modified` or `deleted`. One more line counts the files of other sessions, and another those that belong to none. `--all` lists every file.

```console
$ rdm status
No uncommitted changes.
  1 file(s) belong to other changesets and were left untouched …
$ RDM_SESSION=other rdm status
Uncommitted changes:
  added:    projects/demo/tasks/slow-login.md
1 file(s) changed. Run `rdm commit` to persist or `rdm discard --force` to reset.
```

In JSON, `changes` has the lists `user`, `others` and `unattributed`.

When `rdm.toml` names a remote in [`remote.default`](configuration.md#keys), the command also says how many commits the plan repo is ahead of it and behind it, as of the last fetch. `--fetch` fetches first. A remote that only the user's own configuration names is not looked at.

## Discard

`rdm discard --force` puts the files of the changeset back to the last commit, removes those that were new, and empties the changeset.

A file that something else changed afterwards is left as it is, and named on a `skipped:` line, but one that was deleted is put back. The command still exits with 0.

`rdm discard --all --force` puts back every changed file. It first lists the other changesets whose work it destroys. It empties no changeset, so `rdm commit` there skips a file that is gone, and refuses one that is back at the last commit. `rdm session discard <id> --force` ends that. Discarded work cannot be brought back.

## The server's session

A running server is one session. Its changeset is the one of `--changeset <id>`, else it is [found as for a command](sessions.md#which-session-a-command-belongs-to) once, when the server starts. [Staging](../server/staging.md#what-happens-to-a-change) says when its changes are committed.

## Refusals

Two sessions can change the same document. rdm refuses the command that would lose the other's change. Nothing is written or committed then, and it exits with 1.

| Message | Cause | What to do |
|---|---|---|
| `refusing to write <document>: it changed on disk after this command read it …` | Another command wrote it in between | Run the command again |
| `refusing to commit <document>: another session overwrote it …` | The file is no longer what this changeset wrote | Run the command that made the change again, and commit. The commit then has both changes |
| `refusing to commit the deletion of <document> …` | Another session made it again after this changeset deleted it | Delete it again if that is still right, and commit |
| `the plan repo is busy: another rdm process has held it for 30 s …` | A write, commit or discard waited too long | Run the command again |
| `discarding changes is irreversible — pass --force to confirm` | `--force` is missing | Add it |

Files are compared by their content, so the same text written twice is no conflict. A file that is not text, and an entry of a changeset without a `digest`, are not compared.

An editor or a git command does not take part in the waiting. Without git support, rdm processes do not wait for each other either.
