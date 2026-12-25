# Access levels

Without [access settings](access-settings.md) the server asks nobody who they are, and every request may do all that the server does. With them, each request has a level or is refused.

## The levels

Each level includes those above it:

| Level | Allows |
|---|---|
| `read` | Seeing every page, document and file, and running each operation that changes nothing |
| `write` | Changing plan data. The changes are [staged](staging.md) |
| `commit` | Committing and discarding what is staged, whoever staged it |
| `sync` | [Fetching, pulling and pushing](syncing.md), if the server runs with `--allow-sync`. Without that it allows the same as `commit` |

- **There is no level for a single project.** Whoever may read sees everything in the plan repo, and [committed source code](operation-policy.md#source-repositories) of a project with a local source repository.
- **With [`--autocommit`](staging.md#--autocommit)** a change is committed at once, so it needs `commit`. A user with `write` can only read there.
- **What a request does decides, and not its method.** A route that is declared to read and writes all the same is refused, and nothing is written.

The tables of the other pages have the level of each address. `/healthz` needs none.

## The checks

```mermaid
flowchart TD
    start(["request"]) --> forgery{"Host and sender in order?"}
    forgery -- no --> f403["403"]
    forgery -- yes --> health{"Is it /healthz?"}
    health -- yes --> ok200["200"]
    health -- no --> any{"Does it have any level?"}
    any -- no --> a403["403"]
    any -- yes --> found{"Is something served there?"}
    found -- no --> n404["404 or 405"]
    found -- yes --> policy{"Is the operation served?"}
    policy -- no --> p403["403"]
    policy -- yes --> level{"Is the level high enough?"}
    level -- no --> l403["403"]
    level -- yes --> run["run it"]
    run --> writes{"Does it write more than it declared?"}
    writes -- yes --> w403["refused, nothing written"]
    writes -- no --> done(["answer"])
```

- A request that has not even `read` gets 403 everywhere, also at an address that does not exist. So it learns nothing about what there is.
- A [hook](authorization-hook.md#the-question) is asked once for the level that the address needs, instead of twice as in the picture.
- The input is looked at after the level.

## What a page offers

The buttons that commit, discard, [fetch, pull and push](syncing.md#pages) are only on the pages of a request that may do so. The forms that edit are there for everybody who may read, and show the refusal.

## Refusals

Each is a 403, as a [page or as JSON](errors.md#the-form).

| Message | Cause |
|---|---|
| ``This request needs the `<level>` level, which it does not have.`` | The level is too low. Somebody without any level reads `read` here |
| ``refused the call to `<operation>`: this request needs the `<level>` level …`` | The same, for a page or another route of an extension |

If the user is not known at all, the message says why: see [proxy headers](proxy-headers.md#refusals) and the [authorization hook](authorization-hook.md#refusals).
