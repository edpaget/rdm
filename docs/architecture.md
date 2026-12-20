# Architecture

rdm is a Rust workspace with a layered architecture. The core library is the source of truth; CLI and server are thin adapters that parse input, call core, and format output.

## Crate Layout

```
rdm (workspace)
├── rdm-kernel/       # library: the document kernel — documents, kinds, links, edges, tags, source port, store/session/lock machinery
├── rdm-host/         # library: the extension host — extension API, operation registry and dispatcher, built-in transport, kernel query operations (over rdm-kernel)
├── rdm-extkit/       # library: glue the built-in extensions share — input/output, core-error mapping, schema fragments, the status-write environment (not an extension)
├── rdm-ext-tasks/    # library: the built-in `tasks` extension — task commands as host operations (over rdm-host, rdm-core and rdm-extkit)
├── rdm-ext-projects/ # library: the built-in `projects` extension — project, config, model, verify and describe operations
├── rdm-ext-search/   # library: the built-in `search` extension — search, backlog report and tag list operations
├── rdm-ext-plans/    # library: the built-in `plans` extension — plan operations
├── rdm-ext-runs/     # library: the built-in `runs` extension — run records and cost reporting, and their operations (also over rdm-transcript)
├── rdm-ext-links/    # library: the built-in `links` extension — link, backlinks and link-migration operations
├── rdm-ext-roadmaps/ # library: the built-in `roadmaps` extension — roadmap, phase, list, next and tree operations
├── rdm-ext-reviews/  # library: the built-in `reviews` extension — review operations
├── rdm-ext-agent-config/ # library: the built-in `agent-config` extension — the guide, skills, workflows, agents and plugin tree `rdm agent-config` emits (no operations)
├── rdm-core/         # library: data model, domain rules, parsing, validation, display (over rdm-kernel)
├── rdm-cli/          # binary: CLI porcelain over rdm-core (clap); compiles built-in extensions in by cargo feature (`ext-tasks`, `ext-projects`, `ext-search`, `ext-plans`, `ext-runs`, `ext-links`, `ext-roadmaps`, `ext-reviews`, `ext-agent-config`, all default)
├── rdm-server/       # binary: REST API over rdm-core (axum)
├── rdm-store-fs/     # library: filesystem Store implementation (atomic writes)
├── rdm-store-git/    # library: git-backed Store implementation (wraps rdm-store-fs)
├── rdm-git/          # library: git primitives, GitSourceRepo, GitWorktreeRepo
├── rdm-transcript/   # library: Claude Code session transcripts — the TranscriptSource port, token accounting, the filesystem reader
└── rdm-devtools/     # repository-only tooling: smoke runs, measurement harnesses, fixtures
```

## Core Is the Source of Truth

Each domain rule lives in the extension crate (`rdm-ext-*`) that owns it, with that feature's business logic, its kinds' typed models and their parsing; `rdm-core` holds only the shared layer that more than one extension must agree on, over the mechanism in `rdm-kernel`. The core crate performs no filesystem or network I/O — all storage is abstracted behind the `Store` trait, and I/O implementations live in separate crates (`rdm-store-fs`, `rdm-store-git`).

New interfaces — whether an editor integration or a WASM module — import and call `rdm-core`. They do not duplicate logic.

## The Kernel Boundary

`rdm-kernel` is the mechanism `rdm-core` is built on. It depends on no other rdm crate, so nothing in it can name a domain type.

**In the kernel:** the generic document (`doc::Doc`) and the frontmatter reader and writer (`frontmatter`); the kind registry (`kind`), which says where each kind of document lives, how it is identified, its aliases, reference fields and parts; the `rdm:` link grammar over a registry (`link::parse_in`, `extract_links_in`); the edge table (`edge`); tags over documents of any kind (`tags`); the read-only source-repository port (`SourceRepo`), its history extension (`ChangeSource`), its linked-worktree extension (`WorktreeRepo`, `LinkedWorktree`) and its in-memory double (`source`); the `Store`/`VersionedStore` traits, `MemoryStore` and the staging overlay (`store`); the session identity and changeset journal (`session`); and the advisory lock (`lock`).

**Not in the kernel:** every kind rdm ships and every rule about it. Each kind, its declaration and its typed model belong to the extension that owns it, which declares them to the host it is registered on (`rdm_host::Extension::kinds`): `task` to `rdm-ext-tasks`, `plan` to `rdm-ext-plans`, `roadmap` and `phase` to `rdm-ext-roadmaps`, `review` to `rdm-ext-reviews` and `run` to `rdm-ext-runs`. The kind registry's base (`rdm_core::vocabulary::base_registry()`, which declares no kind), the reference grammar and the field types kinds share, change reviews and their in-memory `ChangeSource` double `MemoryChangeSource`, the worktree observation vocabulary (`rdm_core::worktree::{WorktreeCheck, WorktreeObservation}`, the data the worktrees and gates extensions exchange), display and config all stay in `rdm-core`, as does resolving whether the `reviewed` gate is enabled; agent-config has moved out, to the `rdm-ext-agent-config` crate, search and the backlog report to `rdm-ext-search`, model policy, with the `[models]` config table it reads, to `rdm-ext-models` (core keeps that table only as an opaque value, so rewriting a config file keeps it), the `reviewed` transition gate to `rdm-ext-gates`, and the worktree and review-source policy (the probe over the `WorktreeRepo` port, the review-source pin, the worktree side of a status write, `rdm worktree` and `verify run`) to `rdm-ext-worktrees`.

```
rdm-kernel            (no rdm dependency)
rdm-host          -> rdm-kernel
rdm-core          -> rdm-kernel
rdm-extkit        -> rdm-host, rdm-core
rdm-ext-*         -> rdm-host, rdm-core, rdm-extkit (rdm-ext-runs also rdm-transcript)
rdm-store-fs      -> rdm-kernel
rdm-git           -> rdm-kernel
rdm-store-git     -> rdm-kernel, rdm-git, rdm-store-fs
rdm-transcript    (no rdm dependency)
rdm-cli           -> rdm-core, rdm-host, rdm-extkit, each rdm-ext-* (feature `ext-*`) and the backends
rdm-server        -> rdm-core, rdm-host, rdm-extkit, rdm-ext-{search,gates,reviews,roadmaps,runs,tasks} and the backends
rdm-devtools      -> rdm-core, rdm-ext-runs, rdm-ext-models, rdm-transcript and the backends
```

**The extension host.** `rdm-host` sits beside `rdm-core`, over the kernel alone, so it cannot see a domain kind: an extension is written against the same API whether it is compiled in or, later, a separate program. It holds the extension API (`Manifest`, `OperationSpec`, the `Extension` and `Host` traits), the operation registry and dispatcher (`ExtensionHost`), and the built-in `kernel` extension. A first-party extension is an `rdm-ext-*` crate over `rdm-host`, `rdm-core` and the shared `rdm-extkit` (not an extension), never over another extension crate, compiled into `rdm` behind a cargo feature; every first-party command family is one. The repositories an operation reads beyond the plan repo reach it as workspace ports the adapter attaches. See [`extension-host.md`](extension-host.md).

`rdm-core` re-exports each kernel module at its old path (`rdm_core::store`, `rdm_core::kind`, `rdm_core::link`, …) and the crate itself as `rdm_core::kernel`, so the adapters depend on `rdm-core` alone. The backends implement the kernel's traits and so depend on `rdm-kernel` directly. `rdm-store-fs` depends on the kernel only: it names a document in an error message through the kind registry its caller attaches (`FsStore::with_kinds`, `KindRegistry::label_path`). `rdm-store-git` depends on the kernel, `rdm-git` and `rdm-store-fs` only: it names documents in errors through the registry its caller attaches (`GitStore::with_kinds`), returns merge conflicts as raw paths that the host's `repo.conflicts` operation classifies and words, and leaves the `--format json` documents to the CLI. `rdm-git` depends on the kernel only: it implements the kernel's source ports (`GitSourceRepo` for `SourceRepo` and `ChangeSource`, `GitWorktreeRepo` for `WorktreeRepo`) and keeps its own worktree naming, while which plan items exist, which are done and how a review source is chosen live in the worktrees extension (`rdm-ext-worktrees`) over those ports. So all three adapters — `rdm-store-fs`, `rdm-store-git` and `rdm-git` — depend on the kernel and each other only, and every git process still runs in `rdm-git`.

**Errors.** `rdm_kernel::Error` is a closed enum of what the kernel and its trait implementations raise. `rdm_core::Error` converts each kernel variant into a like-named variant with the same message, so `?` carries a kernel error into core unchanged and the server's exhaustive mapping over `rdm_core::Error` covers it. A kind's view check returns a `ViewError` wrapping its own error; the kernel raises it as `Error::ViewRefused`, and the conversion downcasts it back into the `rdm_core::Error` the check raised.

## The Store Trait

All persistence goes through the `Store` trait. Core never touches `std::fs` or any concrete I/O type.

- **`PlanRepo<S: Store>`** is generic over any `Store` implementation.
- **`FsStore`** (in `rdm-store-fs`) provides filesystem storage with atomic writes via temp-file + rename.
- **`GitStore`** (in `rdm-store-git`) wraps `FsStore` and adds git commits after each mutation.
- **`MemoryStore`** (in `rdm-kernel`, re-exported as `rdm_core::store::MemoryStore`) is a first-class in-memory implementation used by all core tests — not a mock.

Staging semantics are built in: `Store::write()` and `Store::delete()` stage changes; `Store::commit()` flushes them atomically. Reads see staged changes before commit (read-your-own-writes).

## Interaction Layers Are Thin Adapters

CLI commands parse arguments with `clap`, call the appropriate `rdm-core` function, and print the result. HTTP handlers extract path/query params, call core, and return a response. Neither layer contains business logic.

The server supports content negotiation: `application/hal+json` for API consumers (with `_links` for discoverability), `text/html` for browsers (via Askama templates), and RFC 9457 Problem Details for errors.

## Error Handling

- **`rdm-core`**: hand-written error enums implementing `std::error::Error` + `Display`. Each variant is a matchable domain concept (`ProjectNotFound`, `DuplicateSlug`, `FrontmatterParse`). No `anyhow` or type erasure in the library.
- **`rdm-cli` / `rdm-server`**: use `anyhow` with `.context()` for readable error chains. The server maps each core error variant to an HTTP status code exhaustively.

## Documents Are YAML Frontmatter + Markdown

Every persistent item (roadmaps, phases, tasks, projects) is stored as a markdown file with YAML frontmatter. The `Document<T>` generic wrapper enforces this structure. `Document::parse()` and `doc.render()` are symmetric — round-tripping preserves content.

rdm generates no derived index file. `rdm list --format markdown` produces a browsable snapshot on demand instead — see [`docs/index-removal.md`](index-removal.md) for the removal decision.

## Further Reading

- [File Formats](file-formats.md) — directory layout, frontmatter fields, and file conventions
- [Architectural Principles](principles.md) — the full set of design principles governing the codebase
- [gix Migration Spike](gix-migration-spike.md) — evaluation of consolidating `rdm-git`/`rdm-store-git`'s CLI shell-outs onto `gix` alone (no-go, as of 2026-07-16)
