# Concurrent writes

Several clients can use the server at once, and at the same time others can work in the plan repo with `rdm` or an editor. This page says what each of them sees.

## What a request sees

- **A change is whole or not there.** When a request fails, it has changed no document, and no other request of this server has seen a part of it. If the disk fails at the wrong moment, another process can see a part for a short time.
- **Each document is read whole,** old or new. A request that reads several can see some from before another change and some from after it. Only the documents that it writes are checked for changes since it read them.
- **What was answered with 200 or 201 can be committed.** A commit or a discard at the same moment takes in all of the change, or nothing.

## One after the other

Two sessions that change different files do not get in each other's way: each commits its own. When they change the same file one after the other, nobody is refused. What becomes of it depends on who was last:

| Last was | `repo.commit` | `repo.discard` |
|---|---|---|
| The server | Commits the file as it is, with what the other had not committed | Puts the file back to the last commit. **The other's work is lost** |
| Another session or an editor | Is refused with 409 | Leaves the file as it is, and names it in `skipped`. It is then no longer the server's |

So commit your own work before somebody saves the same document through the server.

The server does not notice that a client sends an old text. Whoever opened a page an hour ago and saves it now replaces what was changed since. Read the item again before you send its `body`.

## At the same time

Changes, commits and discards of all rdm processes wait for each other, and so does the last step of a [pull](syncing.md#operations). Reading does not wait.

- A request whose document was changed while it ran is refused.
- So is one that waited too long.

Both are 409: [lost updates](errors.md#lost-updates) says what to do.
