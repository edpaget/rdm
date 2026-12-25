# Syncing

The server can fetch from, pull from and push to the git remotes of the plan repo. Remotes themselves are added and removed at the shell.

## Switching it on

The examples ask a server that was started with `rdm serve --allow-sync`.

| Flag | Meaning |
|---|---|
| `--allow-sync` | Requests may sync. Without it, the server never uses the network for a remote |
| `--sync-timeout <seconds>` | How long one operation may take |

[Configuration](../plan-data/configuration.md#keys) has the variables, keys and defaults. The plan repo's `rdm.toml` cannot set them.

- **Who may:** requests with the level [`sync`](access-levels.md#the-levels). Without access settings that is every request.
- **With whose rights:** git runs as the user of the server, with that user's keys and stored passwords. It cannot ask for anything. If a remote needs a password, or has a host key that is not known yet, run `rdm remote fetch` once at a shell, as that user.
- **Give a remote an address without a password.** rdm leaves it out of what it prints, but while git runs, other users of the machine can see it in the list of processes. A credential helper of git can keep it instead.
- **Whoever can push to the remote** can change the plan repo, and is trusted like somebody at the shell. A pull can bring another `rdm.toml` or a project with a local [`source.repo`](operation-policy.md#source-repositories). It cannot change access settings, remotes, or which extensions run.

## Operations

They are [called](operations.md#calling) as any other. `name` is a remote of the plan repo, and without it the default one is used, which is [`remote.default`](../plan-data/configuration.md#keys). An address is not accepted.

| Operation | Does |
|---|---|
| `remote.list` | Lists the remotes, without passwords in their addresses |
| `remote.fetch` | Asks the remote what is new. No document changes |
| `remote.pull` | Fetches, and merges what is new |
| `remote.push` | Sends the commits of the current branch to the branch of the same name |

The last three answer with `sync`: the `branch`, and how many commits it is `ahead` and `behind`. It is `null` when that is not known. [Host operations](../extensions/host-operations.md#the-operations) has the other members.

```console
$ git init -q --bare remote.git
$ rdm remote add origin "$PWD/remote.git"
…
$ curl -s -X POST http://127.0.0.1:8400/ops/remote.push -d '{"name": "origin"}' -H 'Content-Type: application/json' | jq -c '.output | [.changed, .sync.ahead, .sync.behind]'
[true,0,0]
```

**A pull changes everything or nothing.** Work that is not committed stays, if it is in files that the pull does not change.

**A conflict is a 200.** When both sides changed the same document and git cannot merge them, `conflict` is `true`, `changed` is `false`, and `conflicted` lists the documents. Nothing was changed. To resolve it, commit everything and run `rdm remote pull` at the shell, then `rdm resolve <file>` for each. While that merge is open, documents can still be saved, but [not committed or discarded](operation-policy.md#refusals).

## Time limits

An operation is stopped when its time is over, and when the server stops. The remote may have taken a push all the same: fetch to find out.

It goes on when the client goes away. So if a proxy gives up earlier than the server, look what happened before you try again.

One operation runs at a time, those at a shell included. The server refuses a second one at once, and a command at a shell waits a while for its turn. Other requests are answered meanwhile. They wait only while a pull changes the files.

## Pages

With `--allow-sync`, the pages that have [the banner](staging.md#committing-from-the-pages) have a line below it: how many commits the plan repo is ahead of the default remote and behind it, as of the last fetch. Showing it does not ask the remote. Without a default remote, the line says how to set one.

With one, whoever may sync has the buttons Fetch, Pull and Push there, which need JavaScript. After a pull that changed something, the page is loaded again. If something was typed in it, it asks to copy that and to load it again first, because saving would put the old text back.

## Refusals

| Status | Cause |
|---|---|
| 403 | The server runs without [`--allow-sync`](operation-policy.md#refusals), the level is too low, or `force` is given |
| 400 | No `name` is given and there is no default remote |
| 404 | There is no remote of that name |
| 409 | Another operation is syncing |
| 409 | A file that the pull changes is not committed. The message names the documents |
| 409 | A merge or a rebase is open, no branch is checked out, the remote has no such branch, or the two have no commit in common |
| 409 | The pull would bring a symbolic link, a submodule or an unsafe name, or make a directory of a file. `git pull` at a shell can do it |
| 409 | The remote refuses the push. Mostly it has commits to pull first |
| 502 | The remote cannot be reached, fails, or takes too long |

User names, passwords and the query of an address are left out of every message. A wrong value of a flag, a variable or a key stops the start: `invalid value '<value>' for …`.
