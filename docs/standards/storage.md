---
title: Storage and locks
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-{cli,core,extkit,git,host,kernel,server}/src/**", "rdm-ext-*/src/**", "rdm-store-*/src/**"]
---

### PRINCIPLE-3 — I/O Lives Behind the Store Trait

Every read, write and delete of a plan document goes through the `Store` trait. Core never uses `std::fs`, `std::io` or another concrete I/O type to reach one. What does touch the filesystem directly is listed in [`PRINCIPLE-1`](layering.md#direct-io).

#### The trait and its backends

- **`Store` is the only seam for plan data.** The plan-repo port, `PlanRepo`, covers the session's changeset, merges and remotes. It is not generic over `Store`: a store that has one offers it through `VersionedStore::plan_repo`.
- **The kernel holds the traits and the machinery:** `Store`, `VersionedStore`, `PlanRepo`, `MemoryStore`, the staging overlay, the session journal and the file locks.
- **Each backend is a crate of its own** that implements the kernel's traits and returns `rdm_kernel::Result`. `rdm-store-fs` provides `FsStore`, which writes atomically through a temporary file and a rename. `rdm-store-git` provides `GitStore`, which wraps `FsStore`, adds git commits and implements `PlanRepo`. A new backend, such as S3 or SQLite, is a new crate.
- **Writes are staged.** `Store::write()` and `Store::delete()` stage a change, and `Store::commit()` flushes all of them atomically. A read sees what is staged. So a batch of changes never reaches the disk in part. [Staging](../specs/architecture/storage.md#staging) says what a caller sees.
- **`MemoryStore` is a complete store,** staging included, and not a mock. Core's tests use it directly.

#### Machinery is not data

The session and lock machinery knows no domain type and no plan document, and does not use a `Store`. It lives in the kernel because more than one backend needs the same behavior, and two copies of a concurrency state machine would diverge.

The kernel has two lock primitives, which differ in what it means not to get the lock:

| | `lock::FileLock` | `lock::AdvisoryLock` |
|---|---|---|
| Protects | A section nothing else protects | Nothing: it only spares a wasted attempt in the common case |
| Without the lock | The operation is refused | The operation goes on |
| Callers | The filesystem store's tree lock, and the git store's sync lock (`<git-dir>/rdm/sync.lock`), which one fetch, pull or push holds from beginning to end. Also the agent launcher's lock, which a command holds while it changes the session records. A launch holds it until its start has been decided, in every place, the editor's command and the background start included | The scoped commit, whose compare-and-swap on HEAD is what makes it correct |

#### Locks are taken in one order

1. A request's turn with a shared extension process.
2. The sync lock, which only a fetch, a pull and a push take.
3. The tree lock (`FsStore::lock_tree`).
4. The store's in-process lock on its root.
5. A commit's own lock, or the journal's.

Then:

- **No extension is called or waited for while any of locks 2 to 5 is held.** An extension's call may take them.
- **The sync lock never meets a turn,** because the host refuses `remote.*` from inside another call. It is held while a remote answers, so nothing that writes, commits or discards may take it.
- **Short locks are held for one lookup or update,** with nothing taken, read or called meanwhile. They are the lock on the table of turns, the lock of the edge cache (`rdm_host::EdgeCache`), and those on the state and the kept files of the index of last commits (`rdm_host::HistoryIndex`).
- **The update turn of that index is held while git reads new commits.** A call may take it while it has its turn with an extension process, never the reverse. Whoever holds it takes no store lock and calls no extension.
- **The agent launcher's lock meets none of these.** While it is held, nothing writes to a store and no other extension is called.

#### Why

With I/O kept out, core is pure logic: it assumes no filesystem and no platform, and its tests run in memory with nothing to clean up. The storage backend becomes a choice made where rdm is deployed, with no change to a domain rule. One lock order means that two operations cannot each hold what the other waits for.
