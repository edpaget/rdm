# The shared layer

Extensions [do not depend on each other](../../decisions/extensions-do-not-depend-on-each-other.md). What several of them have to agree on is therefore below all of them, in `rdm-core`. Two smaller libraries hold what the built-in extensions, and what the makers of web pages, have in common.

The rule for what may be added is in [Layering](../../standards/layering.md#what-each-layer-holds).

## What is shared

"The adapters" are the CLI and the server. The table names who uses a part directly. [The toolkit](#the-extension-toolkit) uses many of them too, for the extensions that call it, and is not listed. Neither is `rdm-devtools`, which is not shipped.

| Part of `rdm-core` | Who uses it | What they have to agree on |
|---|---|---|
| The names of kinds, layouts and relations, and which slugs are reserved | Gates, links, plans, reviews, roadmaps, runs, search, tasks, worktrees, the adapters | One spelling. A link that one extension writes is read by another |
| The names of items: how `task/fix-login` or `phase/auth/1` is read and written | Links, plans, reviews, roadmaps, tasks, gates, worktrees, guidance, search, web, the CLI | The same text names the same item for all of them |
| What a review can be about | Reviews, plans, links, gates, guidance, roadmaps, tasks, web, worktrees | Which target a text such as `change/<sha>` stands for |
| Fields and their values: priority, difficulty, tier, effort, the override of a gate | Roadmaps, tasks, runs, models, gates | Which values there are, how each is written and how it is printed |
| Documents as they are read and written with typed fields | The owners of the kinds, projects | A document that one rdm wrote loads in another, and [keys that nobody declares](../plan-data/undeclared-keys.md) stay |
| Projects, and creating a plan repo | The adapters, projects, and all that list projects or check that one exists | What a project is. `rdm init` creates one before any extension runs |
| Configuration: the two files, their [keys](../plan-data/configuration.md#keys) and which value wins | The adapters, projects, gates, models, roadmaps, links, worktrees, citations, guidance, agent-config, agents, web | One set of keys, checked in one place. A command and the server come to the same value |
| Where the plan repo and the user's configuration are | The CLI, models, projects, agents | It has to be known before there is a host |
| Which source repository is read | Links, the adapters | [The same choice](../review/source-repository.md#where-rdm-looks) wherever a change is reviewed. `rdm link check` is stricter, on purpose |
| Changes of a status | Roadmaps, tasks, worktrees, gates, reviews | What a [change of status](../plan-data/statuses.md) sets and clears, for a phase and for a task. Also the names of the flags `--reason` and `--applied-commit`, which go with some statuses |
| The history of a document over its revisions | Roadmaps, tasks | `rdm phase history` and `rdm task history` list the same commits in the same form |
| New ids made from the time | Reviews, runs | One form, which sorts by time |
| What a review comment or a link points to in code | Links, reviews, web | Backlinks and reviews describe a place and its state alike |
| What is seen in a worktree: which commit, and whether it is clean | Worktrees, gates | One extension looks, and the other decides by it |
| JSON that several commands print, such as the plans of an item | Roadmaps, tasks, links, reviews | A script reads one form |
| The numbers of the lines of a body | Reviews, the CLI | A line that is quoted by its number is the same line for a review |
| Errors | Nearly all built-in extensions, the adapters | What went wrong has the same message and the same class for each of them |

`rdm-core` declares no kind of document and has no operation.

## The extension toolkit

`rdm-extkit` is a library for the built-in extensions. It holds:

- how input is turned into values, and how an error or a warning gets the name of its extension;
- the parts of schemas that many operations repeat;
- how an extension reads items that it does not own: by calling the operations of their owner, so that a missing owner is noticed;
- the steps before a change of status: looking at the worktree and asking the gate;
- when an item was last changed, as the lists show it;
- globs over the files of a source repository;
- how text of a source repository is made safe to show;
- which revisions of a source repository are read, and for whom. [Source revisions](../server/source-revisions.md) says what follows for a client of the server.

What it does by calling operations, a program can do too.

## The HTML library

`rdm-html` turns markdown and `rdm:` links into HTML, and has the page frame, the stylesheet and the form of HAL answers. The pages of `rdm-ext-web` and those that `rdm-server` makes itself therefore look alike. It takes the address of a document's page from the host, and knows no kind.

## What is not shared

- **What one feature decides or refuses** is in the extension of that feature, with its own error codes.
- **A program that is an extension** links none of these libraries. It has the [messages of the protocol](../extensions/protocol.md), and what it has to agree on with others is in [the specs of plan data](../plan-data/README.md).
- **Configuration has no part for extensions.** `rdm.toml` has fixed keys, and an extension [cannot declare one](../../decisions/problems-are-warnings-on-the-result.md). Two [tables](../plan-data/configuration.md#tables-that-are-not-keys), `[models]` and `[agents]`, each hold the settings of one built-in extension.
