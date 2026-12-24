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
| Shared libraries | `rdm-host`, which runs extensions; `rdm-extkit`, the glue extensions share, and not one itself; `rdm-html`, the rendering that `rdm-server` and `rdm-ext-web` share |
| Extension, `rdm-ext-*` | One feature whole: its rules, operations, refusals, JSON and rendering, and the declaration, typed model and parsing of each kind it owns |
| Adapter, `rdm-cli` and `rdm-server` | Wiring a store to an extension host, dispatching operations and formatting output ([`PRINCIPLE-2`](adapters.md#principle-2--interaction-layers-are-thin-adapters)) |

[What the shared crates hold, and why](../extension-architecture.md#what-the-shared-crates-hold-and-why) lists core's modules, each with the reason it is shared.

- **A feature's crate is its one source of truth.** Its command and its host operations both call it.
- **The host assembles the kind registry.** It starts from `rdm_core::vocabulary::base_registry()` and adds the kinds each extension declares (`rdm_host::Extension::kinds`). An adapter reads the registry of its host.
- **Claude Code's transcripts are not plan data.** Reading them and counting their tokens lives in `rdm-transcript`.

#### What each crate may depend on

A crate depends only on crates its arrows point to:

```mermaid
flowchart TD
    cli[rdm-cli] --> server[rdm-server]
    cli --> ext["rdm-ext-*"]
    cli --> core[rdm-core]
    cli --> host[rdm-host]
    cli --> storegit[rdm-store-git]
    cli --> storefs[rdm-store-fs]
    cli --> git[rdm-git]
    server --> core
    server --> host
    server --> html[rdm-html]
    server --> storegit
    server --> storefs
    server --> git
    ext --> extkit[rdm-extkit]
    ext --> core
    ext --> host
    ext -. "rdm-ext-web only" .-> html
    ext -. "rdm-ext-worktrees only" .-> git
    ext -. "rdm-ext-runs only" .-> transcript[rdm-transcript]
    extkit --> core
    extkit --> host
    html --> host
    storegit --> storefs
    storegit --> git
    core --> kernel[rdm-kernel]
    host --> kernel
    storefs --> kernel
    git --> kernel
```

- **Any crate drawn above `rdm-kernel` may depend on it directly,** and does so to name a kernel item. Only the crates that depend on nothing else show the arrow. `rdm-kernel` and `rdm-transcript` depend on no rdm crate.
- **The graph covers `[dependencies]`.** Tests may depend on more, and so may `rdm-devtools`, which is not shipped.
- **An extension never depends on another extension.** It reaches one through the host's `call`.
- **`rdm-server` depends on no extension.** It learns of them from its host.
- **Core and the kernel know neither their consumers nor their storage backend.** Backends, `rdm-git` and `rdm-host` do not reach core, so they cannot see a domain type.

#### Crossing between extensions

- **An extension reads another's kinds through the host,** by operations such as `task.*`, `roadmap.*`, `phase.*`, `plan.*` and `review.*`, by the helper `rdm_extkit::items::PlanItems`, or by the registry. Of the extensions, only the owner calls its readers, such as `list_plans` and `list_reviews`; `rdm-devtools` may call them too.
- **An operation reads git through the host's workspace ports.** The exception is a local operation of `rdm-ext-worktrees` (`worktree.add`, `worktree.remove`, `verify.run` and the like), which `rdm worktree` and `rdm verify run` run and which uses `rdm-git` itself.

#### New interfaces and formatting

- **A new interface builds an extension host and calls its operations,** whether it is a frontend or a WASM module. It repeats no logic and calls no extension crate directly.
- **Formatting goes where it is reused.** Display logic more than one kind and interface need lives in `rdm_core::display`, and a feature's output in its extension. Formatting for one interface, such as terminal colors or HTML templates, stays in the crate of that interface.

#### Direct I/O

Everything that represents plan data goes through the `Store`, without exception ([`PRINCIPLE-3`](storage.md#principle-3--io-lives-behind-the-store-trait)). Core and the kernel use `std::fs` directly in two cases only, both of which a store depends on:

- **(a) Locating the plan repo:** resolving its root and the configuration, in core. This happens before a `Store` can be built.
- **(b) Out-of-band coordination state:** the session lease and journal and the lock files under `.git/rdm/`, in the kernel. They are never committed. They guard a flush, a commit or a discard, so they cannot go through the flush they guard, and must not be staged as plan data.

A new module with direct I/O in core or the kernel fits one of these cases and names it in its module docs. Anything else belongs in an I/O crate. A third case needs a change to this document.

`rdm-ext-agent-config` is exempt in one operation. `agent-config.emit`, which `rdm agent-config` runs, writes skills and plugin files into a consumer's source repository, and removes the workflows a newer one superseded. That repository is not a plan repo and has no store. The operation is local, so it writes from the adapter's process. The crate's generators return content and touch no file.

#### Why

When a rule lives in one place, every consumer gets each fix to it. A duplicated rule will diverge. The compiler enforces the layers: the kernel cannot name a domain type, because it depends on nothing that has one. Direct I/O is limited to what a store depends on: behind the trait, that code would be no easier to test, and the dependency would run the wrong way.
