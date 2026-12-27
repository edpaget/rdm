---
title: Layering
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-*/src/**", "rdm-*/Cargo.toml"]
---

### PRINCIPLE-1 — Core Is the Source of Truth

Each domain rule lives in one place: the extension crate (`rdm-ext-*`) that owns it, or `rdm-core` when more than one extension must agree on it.

#### What each layer holds

| Layer | Holds |
|---|---|
| Kernel, `rdm-kernel` | Mechanism: generic documents and their frontmatter, the kind registry, `rdm:` links, the edge table, tags, the read-only source port, the relocate primitive, and the store, session and lock machinery. It names no domain kind |
| Core, `rdm-core` | What more than one extension must agree on. It declares no kind, and re-exports nothing from the kernel |
| Shared libraries | `rdm-host`, which runs extensions; `rdm-extkit`, the glue extensions share, and not one itself; `rdm-html`, the rendering that `rdm-server` and `rdm-ext-web` share; `rdm-process`, which runs a program that must end in time, and uses the file system only for unnamed temporary files |
| Extension, `rdm-ext-*` | One feature whole: its rules, operations, refusals, JSON and rendering, and the declaration, typed model and parsing of each kind it owns |
| Adapter, `rdm-cli` and `rdm-server` | Wiring a store to an extension host, dispatching operations and formatting output ([`PRINCIPLE-2`](adapters.md#principle-2--interaction-layers-are-thin-adapters)) |

[What is shared](../specs/architecture/shared-layer.md#what-is-shared) says who uses each part of `rdm-core`, and what they have to agree on.

- **A feature's crate is its one source of truth.** Its command and its host operations both call it.
- **The host assembles the kind registry.** It starts from `rdm_core::vocabulary::base_registry()` and adds the kinds each extension declares (`rdm_host::Extension::kinds`). An adapter reads the registry of its host.
- **Claude Code's transcripts are not plan data.** Reading them and counting their tokens lives in `rdm-transcript`.

#### What each crate may depend on

A crate depends only on the crates that its row names:

| Crate | May depend on |
|---|---|
| `rdm-cli` | `rdm-server`, `rdm-ext-*`, `rdm-core`, `rdm-host`, `rdm-store-git`, `rdm-store-fs`, `rdm-git`, `rdm-kernel` |
| `rdm-server` | `rdm-core`, `rdm-host`, `rdm-html`, `rdm-store-git`, `rdm-store-fs`, `rdm-git`, `rdm-kernel` |
| `rdm-ext-*`, every extension | `rdm-extkit`, `rdm-core`, `rdm-host`, `rdm-kernel` |
| `rdm-ext-web`, and no other extension | also `rdm-html` |
| `rdm-ext-worktrees`, and no other extension | also `rdm-git` |
| `rdm-ext-runs`, and no other extension | also `rdm-transcript` |
| `rdm-ext-agents`, and no other extension | also `rdm-process` |
| `rdm-extkit` | `rdm-core`, `rdm-host`, `rdm-kernel` |
| `rdm-html` | `rdm-host`, `rdm-kernel` |
| `rdm-store-git` | `rdm-store-fs`, `rdm-git`, `rdm-kernel` |
| `rdm-git` | `rdm-kernel`, `rdm-process` |
| `rdm-core`, `rdm-host`, `rdm-store-fs` | `rdm-kernel` |
| `rdm-kernel`, `rdm-process`, `rdm-transcript` | no rdm crate |

[Components](../specs/architecture/components.md#dependencies) draws the layers and says what each crate depends on now.

- **A crate that names a kernel item depends on `rdm-kernel` itself.**
- **The table covers `[dependencies]`.** Tests may depend on more, and so may `rdm-devtools`, which is not shipped.
- **An extension never depends on another extension.** It reaches one through the host's `call`.
- **`rdm-server` depends on no extension.** It learns of them from its host.
- **Core and the kernel know neither their consumers nor their storage backend.** Backends, `rdm-git` and `rdm-host` do not reach core, so they cannot see a domain type.

#### Crossing between extensions

- **An extension reads another's kinds through the host,** by operations such as `task.*`, `roadmap.*`, `phase.*`, `plan.*` and `review.*`, by the helper `rdm_extkit::items::PlanItems`, or by the registry. Of the extensions, only the owner calls its readers, such as `list_plans` and `list_reviews`; `rdm-devtools` may call them too.
- **An operation reads git through the host's workspace ports.** The exception is a local operation of `rdm-ext-worktrees` (`worktree.add`, `worktree.remove`, `verify.run` and the like), which `rdm worktree` and `rdm verify run` run and which uses `rdm-git` itself. The same crate has one handler that is no local operation and also runs in a server: when a change review is submitted, it writes the ref `refs/rdm/reviews/<id>` with `rdm-git`, and nothing else.

#### New interfaces and formatting

- **A new interface builds an extension host and calls its operations,** whether it is a frontend or a WASM module. It repeats no logic and calls no extension crate directly.
- **Formatting goes where it is reused.** Display logic more than one kind and interface need lives in `rdm_core::display`, and a feature's output in its extension. Formatting for one interface, such as terminal colors or HTML templates, stays in the crate of that interface.

#### Direct I/O

Everything that represents plan data goes through the `Store`, without exception ([`PRINCIPLE-3`](storage.md#principle-3--io-lives-behind-the-store-trait)). Core and the kernel use `std::fs` directly in two cases only, both of which a store depends on:

- **(a) Locating the plan repo:** resolving its root and the configuration, in core. This happens before a `Store` can be built.
- **(b) Out-of-band coordination state:** the session lease and journal and the lock files under `.git/rdm/`, in the kernel. They are never committed. They guard a flush, a commit or a discard, so they cannot go through the flush they guard, and must not be staged as plan data.

A new module with direct I/O in core or the kernel fits one of these cases and names it in its module docs. Anything else belongs in an I/O crate. A third case needs a change to this document.

`rdm-ext-agent-config` is exempt in one operation. `agent-config.emit`, which `rdm agent-config` runs, writes skills and plugin files into a consumer's source repository, and removes the workflows a newer one superseded. That repository is not a plan repo and has no store. The operation is local, so it writes from the adapter's process. The crate's generators return content and touch no file.

`rdm-ext-agents` is exempt for its own records. Its local operations, `agent.*`, keep [one record for each session, and a lock file](../specs/agents/list.md#what-is-recorded), in the user's state directory. That is state of one machine, belongs to no project and is no plan data.

#### Why

When a rule lives in one place, every consumer gets each fix to it. A duplicated rule will diverge. The compiler enforces the layers: the kernel cannot name a domain type, because it depends on nothing that has one. Direct I/O is limited to what a store depends on: behind the trait, that code would be no easier to test, and the dependency would run the wrong way.
