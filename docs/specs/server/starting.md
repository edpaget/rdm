# Starting the server

`rdm serve` starts the server for the plan repo that other commands use in the same place. It runs until it is stopped with Ctrl-C or the signal `TERM`.

## Flags

| Flag | Meaning |
|---|---|
| `--port <port>` | The port, 3000 if none is given |
| `--bind <address>` | The address to listen on, `127.0.0.1` if none is given. Another one [lets others in](request-forgery.md#hosts) |
| `--allowed-host <host>` | A [host name](request-forgery.md#hosts) to answer for besides `localhost` |
| `--changeset <id>` | The [changeset](../plan-data/commit-and-discard.md#the-servers-session) that the server's changes belong to |
| `--autocommit` | [Commit each change](staging.md#--autocommit) at once |
| `--quick-filter <label>:<tag>` | A link on the pages that [filters by a tag](../plan-data/tags.md#quick-filters) |
| `--access-…` | [Who may do what](access-settings.md#settings) |
| `--allow-sync`, `--sync-timeout <seconds>` | [Fetching, pulling and pushing](syncing.md#switching-it-on) |
| `--no-index` | Nothing. It is still accepted so that old scripts run |

Extensions are [read once, at the start](../extensions/shared-processes.md). The server has those that the commands have.

## What it prints

The server prints to stderr. At the start it says, one line each:

- `WARN:` for settings that have no effect, such as access settings in the plan repo;
- `WARN:` for each extension that it [does not take](../extensions/registration.md#refusals);
- [that changes are only staged](staging.md#what-happens-to-a-change), and in which changeset;
- `rdm serve: …`, who may do what: `every request may read, write and commit`, or where [access](access-settings.md) comes from;
- ``rdm serve: a request with the `sync` level may fetch, pull and push …``, with `--allow-sync`;
- `rdm serve listening on http://127.0.0.1:3000`.

Later it prints a `WARN:` line for each staged change, and for what went wrong without failing a request.

## `/healthz`

| Method | Address | Level | Answer |
|---|---|---|---|
| `GET` | `/healthz` | none | 200 without a body, as long as the server runs |

It does not look at the plan repo. A proxy or a monitor can ask it without being a user.

```console
$ curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8400/healthz
200
```

## Builds with fewer parts

A build without some [features](../architecture/components.md#optional-features) has a smaller server:

| Without | Missing |
|---|---|
| `ext-web` | The pages. What is left is `/healthz`, [`/ops`](operations.md), [documents](documents.md) and `/x/…`. `--quick-filter` prints a warning |
| `ext-citations` | The [tour](tour.md) |
| `git` | [Operations](operation-policy.md#the-policy) that commit, discard or sync, [histories](document-history.md), and everything read from a source repository |

An address or operation that is missing is answered with 404.

## Refusals

The server does not start, and exits with 1:

| Message | Cause |
|---|---|
| `failed to bind to <address>` | The port is in use, or this machine does not have the address |
| `rdm serve needs your configuration …` | [The user's own configuration](../plan-data/configuration.md#refusals) cannot be read. Access may depend on it |
| `invalid quick filter: …` | [It](../plan-data/tags.md#quick-filters) has no label or no tag |
| `this plan repo requires extensions …` | [A required extension](../plan-data/repo-requirements.md#refusals) is missing, or the server does not take it |

A wrong [host name](request-forgery.md#refusals), [access setting](access-settings.md#refusals) or [sync setting](syncing.md#refusals) stops the start too.
