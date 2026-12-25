# Host operations

Committing, discarding and syncing the plan repo are operations too, but the host does them itself. They act on the git repository and not on documents. An extension cannot call them.

People use their commands, such as `rdm commit`, and clients of a server call them under `/ops`, [as far as they are served](../server/operation-policy.md#the-policy). The commands are described under [Commit, status and discard](../plan-data/commit-and-discard.md) and [Sessions](../plan-data/sessions.md). This page is about the operations behind them, which have the extension name `repo`.

## The operations

An operation has the command of the same name, `rdm session list` for `session.list`. Those in the group `repo` leave out the group: `rdm commit`.

| Operation | Does | Input | Output |
|---|---|---|---|
| `repo.status` | Lists what is not committed | `all`, `fetch` | `changes`, `merge` if one is going on, `sync` with the default remote |
| `repo.commit` | Commits a changeset | `message`, `changeset`, `all` | `commit`, or `null` if there was nothing, `changeset`, `changes`, `skipped`, `advisory` |
| `repo.discard` | Takes changes back | `force`, `all` | `changes`, `restored`, `skipped`, `merge_aborted` |
| `repo.conflicts` | Lists the files that a merge left in conflict | | `merge`, `unmerged` |
| `repo.resolve` | Marks one as resolved | `file` | `path`, `remaining`, `merge_completed` |
| `session.id` | Names the session | | `id`, and how it was found |
| `session.journal` | Lists what a changeset has recorded | `id` | `id`, `paths` |
| `session.list` | Lists the changesets | | A list of `id`, `liveness`, and `paths`, their number |
| `session.adopt` | Goes on with another changeset | `id` | `id` |
| `session.discard` | Deletes the record of a changeset | `id`, `force` | `id`, `discarded` |
| `session.gc` | Cleans up after sessions that ended | | `leases`, `journals` |
| `remote.add`, `remote.remove` | Changes the git remotes | `name`, `url` | The same |
| `remote.list` | Lists them | | A list of `name` and `url` |
| `remote.fetch` | Fetches | `name` | `remote`, `sync` |
| `remote.push` | Pushes the commits | `name`, `force` | `remote`, `branch`, `commits_pushed`, `changed`, `sync` |
| `remote.pull` | Fetches and merges | `name` | `remote`, `branch`, `commits_merged`, `changed`, `conflict`, `merge_started`, `conflicted`, `sync` |

- `changes` has three lists: `user` for this session, `others` for other sessions, and `unattributed`.
- `sync` has `branch`, `ahead` and `behind`, or is `null` if that is not known.
- `repo.status` looks at [the remote that the plan repo names](../plan-data/commit-and-discard.md#status). If it names none, `sync` is `null`, and `fetch` does nothing.
- An entry of `conflicted` and of `unmerged` has the `path` of a file, and `kind`, `id` and `project` if it is a document.
- `merge_started` says whether a merge with conflicts was left open in the files. `rdm remote pull` can leave one, and a server never does.
- Without `name`, the remote is the default one, [`repo.default-remote`](call-context.md#entries) in the call context.
- `rdm op list` says that they are read-only. That means only that they write no documents.

## Only at top level

These operations run when they are the outermost call: a command, `rdm op call`, or a request to `/ops`. A call from an extension is refused with `host.top-level-only`, before anything has happened, so the extension can go on.

The reason is that everything an operation writes belongs to [one change](changesets.md). A commit in the middle of it would contain half of it.

To learn what waits for a commit, a page reads [`adapter.uncommitted`](call-context.md#entries-of-a-page). To act after a commit, subscribe to [`post-commit`](events.md), which `repo.commit` sends.

## Refusals

| Message | Class |
|---|---|
| `no remote specified …` | `invalid-input` |
| `remote not found: <name> …` | `not-found` |
| `discarding changes is irreversible …`, `refusing to discard changeset <id> without --force …` | `refused` |
| `all and changeset cannot be given together …` | `invalid-input` |
| `operation <operation> acts on the plan repo's version control …`, from a server whose plan repo is no git repository | `refused` |

An rdm that was [built without git](../architecture/components.md#optional-features) does not have these operations, and answers as for any [unknown one](operations.md#refusals).

A fetch, pull or push that fails because of the remote has the class `upstream`. [Commit, status and discard](../plan-data/commit-and-discard.md#refusals) has the messages when two sessions changed the same file.
