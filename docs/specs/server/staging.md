# Staging

The server writes a change to the disk at once, and by default leaves the commit to somebody. This page says how a client learns that something waits, and who can commit it.

## What happens to a change

An answer of 200 or 201 to a change means that it is in the files of the plan repo. It belongs to [the server's changeset](../plan-data/commit-and-discard.md#the-servers-session), which is the same for all clients. It is committed by one of these:

- `rdm commit --changeset <id>` at a shell;
- [the banner of the pages](#committing-from-the-pages);
- `POST /ops/repo.commit`, with `message` if you like.

`repo.commit` commits everything that the server's clients have staged, and nothing of other sessions. `repo.discard` with `force: true` takes back the same.

```console
$ curl -s -o /dev/null -X PATCH http://127.0.0.1:8400/projects/demo/tasks/fix-login -H 'Content-Type: application/json' -d '{"status": "done"}'
$ curl -s -X POST http://127.0.0.1:8400/ops/repo.status -d '{}' -H 'Content-Type: application/json' | jq -c .output.changes.user
[{"change":"modified","path":"projects/demo/tasks/fix-login.md"}]
$ curl -s -X POST http://127.0.0.1:8400/ops/repo.commit -d '{"message": "Done"}' -H 'Content-Type: application/json' | jq -r .output.changeset
example
```

The server says that a commit is needed in three places: at its start, for each change on stderr, and in the headers of the answer.

## Headers

| Header | Value | On |
|---|---|---|
| `x-rdm-changeset` | The id of the server's changeset | Every answer, except `/healthz` and what is refused before the address is looked at |
| `x-rdm-staged` | A warning with the command that commits | Answers to a change |

```console
$ curl -s -o /dev/null -D - -X PATCH http://127.0.0.1:8400/projects/demo/tasks/fix-login -H 'Content-Type: application/json' -d '{"status": "done"}' | grep '^x-rdm'
x-rdm-changeset: example
x-rdm-staged: WARN: mutation staged, NOT committed. Changeset 'example'. Reconcile with: rdm commit --changeset example
```

`x-rdm-staged` can be there although nothing was written: after a `PATCH` that changed nothing, and on some refusals of an operation. Ask `repo.status` what really waits.

## Committing from the pages

While something waits, a banner on the pages says how many files there are, and lists them as `added`, `modified` or `deleted`. It lists only the files of the server's changeset. If the server shares its changeset with the shell that it was started from, the files of that shell are there too.

Whoever has the level [`commit`](access-levels.md#the-levels) has two buttons, which need JavaScript:

| Button | Does |
|---|---|
| Commit changes | `repo.commit`, with the message beside it. Without one, the commit gets a message made from the files |
| Discard changes | Shows the list again and asks. Then `repo.discard` for all files, also those that were added in the meantime |

- After a commit the page is not loaded again, so that nothing that was being typed is lost. After a discard it is.
- What was left out is named: a file that is gone for a commit, and for a discard one that another session has changed since.
- A refusal is shown in the banner.

[Pages of extensions](../extensions/pages.md#a-page-of-ones-own) with a title have the banner too. [Operations](operations.md), [documents](documents.md) and errors do not. There is none in a plan repo without git, or from a server that was built without git.

## `--autocommit`

With `--autocommit`, or `RDM_SERVER_AUTOCOMMIT` set to `1` or `true`, the server commits after each change, and only what is in its changeset. The answers have no `x-rdm-staged` then. A change needs the level [`commit`](access-levels.md#the-levels). Any other value of the variable leaves it off.

## When a commit fails

- **With `--autocommit`** the request succeeds all the same, since the change is on the disk. The server prints a line with `ERROR:` and the command that commits it. Do not send the request again: that would make the change twice. The banner lists the file.
- **`repo.commit`** is answered with 409 when [another session changed a file](errors.md#lost-updates), and with 403 [while a merge is open](operation-policy.md#refusals). Nothing is committed then.
