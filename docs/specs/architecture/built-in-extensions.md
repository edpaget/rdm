# Built-in extensions

What rdm does with plan data is done by extensions, and 16 are built into it. They declare operations and ask the host for documents, as an [extension that is a program of its own](../extensions/README.md) does. This page says what each one owns, and where a program can do less.

## The extensions

Each is a crate, `rdm-ext-` and the name. It owns the operations whose names start as the second column says, and `rdm op list` prints them all.

| Extension | Operations | Kinds of document | Calls operations of |
|---|---|---|---|
| `roadmaps` | `roadmap.*`, `phase.*`, `tree.*` | `roadmap`, `phase` | `tasks`, `plans`, `gates`, `worktrees` |
| `tasks` | `task.*` | `task` | `plans`, `gates`, `worktrees` |
| `projects` | `project.*`, `config.*`, `describe.*`, `verify.resolve` | | |
| `models` | `model.*` | | |
| `search` | `search.*`, `backlog.*`, `tag.*` | | `roadmaps`, `tasks`, `reviews` |
| `plans` | `plan.*` | `plan` | `roadmaps`, `tasks`, `reviews` |
| `reviews` | `review.*`, except `review.source` | `review` | `roadmaps`, `tasks`, `plans` |
| `runs` | `run.*`, `cost.*` | `run` | `roadmaps`, `tasks`, `models` |
| `links` | `link.*`, `migrate.*` | | `reviews` |
| `agent-config` | `agent-config.*` | | `models` |
| `agents` | `agent.*` | | |
| `gates` | `gate.*` | | `plans`, `reviews` |
| `worktrees` | `worktree.*`, `review.source`, `verify.run` | | `roadmaps`, `tasks`, `gates`, `reviews` |
| `guidance` | `guidance.*` | | `roadmaps`, `tasks`, `plans`, `reviews` |
| `citations` | `citation.*`, `tour.*` | | `worktrees` |
| `web` | `web.*` | | `projects`, `roadmaps`, `tasks`, `reviews`, `plans`, `links`, `search` |

`agents` works on no plan data. It starts [sessions of coding agents](../agents/README.md) on the user's machine and lists them. It reads no item, and its sessions belong to no project.

## The host's own two

The host has two extensions more. `kernel` is in every build. Its [`doc.*` and `edge.*`](../extensions/kernel-operations.md) read documents and links of any kind. `repo` has [`repo.*`, `session.*` and `remote.*`](../extensions/host-operations.md), for commits, sessions and remotes, and needs the feature `git`.

## What a program cannot do

- **Take a name that is in use.** A built-in extension is registered first. A trusted program with its name, or with one of its operations, is refused as a whole.
- **Declare a kind of document.** A program can read and write documents of the kinds that there are, and [add fields](../extensions/contributed-fields.md) to them.
- **Load part of rdm.** A built-in extension can use the [shared layer](shared-layer.md). A program has only the [messages of the protocol](../extensions/protocol.md).
- **Change a source repository through rdm.** The host only reads one. The extension `worktrees` changes it by itself, for `rdm worktree` and to [keep reviewed commits](../review/change-reviews.md#kept-commits), and a program can do that too, by running `git`.

## Leaving one out

A build without the [feature](components.md#optional-features) `ext-<name>` lacks the extension's operations, commands and pages. Its documents stay where they are, and are committed as before. Their kind is unknown, so rdm neither lists them nor reads the links in them.

What needs the missing extension does without it or refuses:

- **It does without:** search leaves out what it cannot read, and a page leaves out its part.
- **It refuses,** when it would otherwise say something wrong or skip a check. A repo that turned on `gates.reviewed` is refused as a whole by an rdm without `gates`. [What a repo requires](../plan-data/repo-requirements.md#required-extensions) has the details.
