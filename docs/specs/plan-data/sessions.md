# Sessions

Every command belongs to a session, and what it writes goes into the [changeset](changesets.md) of that session. So several people and agents can work in one plan repo, and each commits only its own work. A command always gets a session. When rdm cannot tell which one, it takes a new one and never one that may be somebody else's.

## Which session a command belongs to

The session has an id. The first of these that gives one decides:

| Order | Source | Id | `rung` |
|---|---|---|---|
| 1 | `RDM_SESSION` | Its value | `1` |
| 2 | The first of `CLAUDE_CODE_SESSION_ID`, `CLAUDE_SESSION_ID`, `PI_SESSION_ID` and `RDM_HARNESS_SESSION_ID`, in this order, that is set and not blank | `h-` and a hash of the variable and its value | `3` |
| 3 | A lease of a process above the command, up to eight levels, the nearest first | That of the lease | `2` |
| 4 | A new lease for the process directly above | `s-` and a random part | `2` |
| 5 | Nothing: no process or no place for a lease can be found | `p-` and a random part, for this command alone | `4` |

`rung` is the number that rdm prints for the source.

An id has only letters, digits, `.`, `_` and `-`, and at most 64 of them. Other characters of `RDM_SESSION` are dropped. A value of which nothing but dots is left counts as not set.

**A lease** ties an id to a running process, such as the shell that commands are typed in. All later commands of that shell find it, and so belong to one session. If two commands make the first lease at the same moment, both get the same id. A lease ends with its process. It is not taken over by another process that later gets the same number.

A git hook, or a program a command starts, finds its session in the same way.

## Giving a harness an identity

A harness is the program that runs an agent and its commands.

| Commands are run by | What to do |
|---|---|
| Claude Code | Nothing. It sets `CLAUDE_CODE_SESSION_ID` |
| pi, for the commands its model runs | Nothing. It sets `PI_SESSION_ID`. See [pi](#pi) |
| A shell someone types in | Nothing. The shell gets a lease with the first command |
| Another harness | Set `RDM_HARNESS_SESSION_ID` once for each session, before the first command: `export RDM_HARNESS_SESSION_ID="$(uuidgen)"` |
| A script or a CI job | Set `RDM_SESSION` to a name of your own |

The value has to stay the same for the whole session and differ between two that run at once. If two sessions use the same value, they are one session.

Without a variable, a harness that starts a new shell for each command makes a new session each time. No work is lost, but a commit does not find what the command before it wrote. `rdm commit` then says so, and prints the variable to set.

### pi

- **Commands that you type with `!`** do not get the variable from pi, so they usually belong to another changeset. To commit what pi's model wrote, name its changeset with `rdm commit --changeset <id>`. `rdm session list` prints the ids.
- **A pi started from Claude Code** inherits `CLAUDE_CODE_SESSION_ID`, which ranks first, so its commands stage into Claude's changeset. To keep the two apart, start it with `env -u CLAUDE_CODE_SESSION_ID -u CLAUDE_SESSION_ID pi`. rdm's extension for pi, where pi loads it, removes both variables itself.
- **Agents that rdm's extension starts** belong to the session of the pi that started them.

## Session commands

| Command | What it does |
|---|---|
| `rdm session id` | Prints the id |
| `rdm session journal` | Lists what the session has written and not yet committed. `--id <id>` asks for another session |
| `rdm session list` | Lists every changeset that holds something, and whether its session [is still there](changesets.md#liveness) |
| `rdm session adopt <id>` | Continues another session. See [adopting](#adopting) |
| `rdm session discard <id> --force` | [Forgets](changesets.md#clean-up) what a session wrote, and leaves the files as they are |
| `rdm session gc` | [Cleans up](changesets.md#clean-up) |

```console
$ rdm session id
example
$ rdm task update fix-login --tags bug --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm session journal
Changeset example journaled 1 path(s):
  write   projects/demo/tasks/fix-login.md
$ RDM_SESSION=other rdm session list
example  1 path(s) (unleased)
```

`rdm session id --format json` prints `id`, `rung`, `resolve_micros`, the time it took to find the id in millionths of a second, and `lease_bootstrapped`, which is `true` when this command made a new lease.

## Adopting

`rdm session adopt <id>` ties the shell it is typed in to another changeset, for example that of a session that ended before it committed. Later commands of that shell belong to it. It works by changing the lease, so it has no effect:

- where a variable decides the session. With one of the harness variables set, the command is refused. With `RDM_SESSION` alone set it reports success, and has an effect only once that variable is gone;
- in a harness that starts a new shell for each command.

There, name the changeset instead, with `rdm commit --changeset <id>` or `RDM_SESSION=<id>`.

rdm does not check that a session has used the id. Adopting a new one starts a changeset of that name. Characters that an id cannot have are dropped.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `failed to adopt changeset <id>: … <variable> is set …` | A harness variable decides the session | 1 |
| `'<id>' is not a usable changeset id …` | Nothing is left of the id to adopt, or only dots | 1 |
| `refusing to discard changeset <id> without --force …` | `--force` is missing | 1 |
