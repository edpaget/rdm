# Operation policy

A client of the server may read and change plan data. What concerns the machine, the work of other sessions, or the remotes of the plan repo is for the person at the server's shell. So some operations are not served, or not with every input.

## The policy

These are all the [operations of the host](../extensions/host-operations.md). A level that is `none` means that the operation is refused to everybody.

| Operation | Level | Refused with | Why |
|---|---|---|---|
| `repo.status` | `read` | `fetch: true` | Fetching needs another level. Call `remote.fetch` |
| `repo.conflicts` | `read` | | |
| `repo.commit` | `commit` | `all: true`, `changeset`, an open merge | It commits only the server's changeset |
| `repo.discard` | `commit` | `all: true`, an open merge | It discards only the server's changeset. `force: true` is needed |
| `repo.resolve` | `none` | | A merge is finished where it was begun |
| `session.id`, `session.journal`, `session.list` | `read` | | |
| `session.adopt`, `session.discard`, `session.gc` | `none` | | They change records of other sessions |
| `remote.list`, `remote.fetch`, `remote.pull` | `sync` | | They need [`--allow-sync`](syncing.md#switching-it-on) |
| `remote.push` | `sync` | `force: true` | The same. A forced push drops what others have pushed |
| `remote.add`, `remote.remove` | `none` | | Whoever can add a remote can send the plan repo there |

A merge is open after `rdm remote pull` met a conflict, until it is resolved. A commit would end it, and a discard would abort it.

## Other operations

An operation that is declared to change something needs the level `write`, and any other `read`. The declaration is `mutates` in `GET /ops/{name}`. An operation that writes without declaring it is refused: with 403 when the request may only read, and with 500 otherwise.

## Local operations

These act on the machine itself, and are refused to everybody:

- `agent-config.emit`, `config.set` and `verify.run`;
- `agent.launch`, `agent.list`, `agent.focus`, `agent.stop`, `agent.register` and `agent.unregister`, which start and find [sessions of coding agents](../agents/README.md);
- `worktree.add`, `worktree.list`, `worktree.current`, `worktree.land-check`, `worktree.land-record`, `worktree.remove`, `worktree.prune`, `worktree.throwaway` and `worktree.throwaway-remove`.

An extension can declare [an operation of its own](../extensions/command-hints.md#hints) as `local`, and it is then refused as well.

## Source repositories

**Which one.** The server opens the source repository of a project when it is a local directory. So a client may not name one: `project.update` is refused with a `source_repo` that is anything but an address of the form `https://…`, `http://…`, `ssh://…`, `git://…` or `user@host:path`. The other fields of a project can be changed.

**What a reader sees.** When somebody at the shell has set a local `source.repo`, whoever has the level `read` can see committed files of it. The [tour](tour.md#what-a-reader-gets-to-see) and `citation.*` show them, `guidance.list` and `guidance.show` the guidance documents, [`guidance.units`](../review/sweep-units.md) the names of files and how many lines and commits they have, and `review.comment`, which needs the level `write`, the text around a quote.

**Which commits.** Only those that a branch, a remote-tracking branch, a tag or `HEAD` leads to. [Source revisions](source-revisions.md) has the rule, and how a client may name one.

**What a client makes the server write there.** One thing: when a change review is submitted, which needs the level `write`, the server adds the ref that [keeps its commits](../review/change-reviews.md#kept-commits). It is none of the refs that decide what a reader sees, so it shows nobody a commit. If it cannot be written, the review is submitted, and the warning is in the server's own output.

## At every depth

What is said here about local operations and source repositories also holds for an operation that another one calls, and for the routes of extensions. The operations of the host cannot be [called from inside](../extensions/host-operations.md#only-at-top-level) at all.

A trusted extension that is a program can do by itself whatever its user on the machine can do. [Trust](../extensions/trust.md#what-a-trusted-program-can-do) says what follows.

## Refusals

All are 403, and nothing was changed. The message names the command to run at the server's shell instead.

| Message | Cause |
|---|---|
| `` `<operation>` is not served over HTTP … `` | Its level is `none` |
| `` `<operation>` with this input is not served over HTTP … `` | It has an input that is refused, or a `source_repo` |
| `` `<operation>` is not served over HTTP while a merge is in progress … `` | `repo.commit` or `repo.discard` while a merge is open |
| `` `<operation>` is served over HTTP only when the server is started with `--allow-sync` … `` | It syncs, and the server may not |
| `` `<operation>` acts on the machine it runs on … `` | It is local |

`repo.discard` without `force` is 409. In a plan repo without git these operations are 409 too, and in a build without git they are 404.

```console
$ curl -s -X POST http://127.0.0.1:8400/ops/repo.commit -H 'Content-Type: application/json' -d '{"all": true}' | jq -r .detail
`repo.commit` with this input is not served over HTTP — run `rdm commit --all` at the server's shell
```
