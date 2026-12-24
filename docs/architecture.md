# Architecture

rdm is a Rust workspace with a layered architecture. Each domain rule lives in the extension that owns it, over the shared core library; CLI and server are thin adapters that parse input, dispatch host operations, and format output.

## Crate Layout

```
rdm (workspace)
├── rdm-kernel/       # library: the document kernel — documents, kinds, links, edges, tags, source port, store/session/lock machinery
├── rdm-process/      # library: runs a program until it ends, a limit is over or it is told to stop, and gives what it printed (over no rdm crate)
├── rdm-host/         # library: the extension host — extension API, operation registry and dispatcher, built-in transport, kernel query operations (over rdm-kernel)
├── rdm-html/         # library: the rendering the server's generic pages and the web extension share — markdown, `rdm:` links, HAL, the base template and the stylesheet (over rdm-host and rdm-kernel; not an extension)
├── rdm-extkit/       # library: glue the built-in extensions share — input/output, core-error mapping, schema fragments, the status-write environment, path globs over a source repository and the rule for which of its revisions are read (not an extension)
├── rdm-ext-tasks/    # library: the built-in `tasks` extension — task commands as host operations (over rdm-host, rdm-core, rdm-kernel and rdm-extkit)
├── rdm-ext-projects/ # library: the built-in `projects` extension — project, config, model, verify and describe operations
├── rdm-ext-search/   # library: the built-in `search` extension — search, backlog report and tag list operations
├── rdm-ext-plans/    # library: the built-in `plans` extension — plan operations
├── rdm-ext-runs/     # library: the built-in `runs` extension — run records and cost reporting, and their operations (also over rdm-transcript)
├── rdm-ext-links/    # library: the built-in `links` extension — link, backlinks and link-migration operations
├── rdm-ext-roadmaps/ # library: the built-in `roadmaps` extension — roadmap, phase, list, next and tree operations
├── rdm-ext-reviews/  # library: the built-in `reviews` extension — review operations
├── rdm-ext-web/      # library: the built-in `web` extension — the project pages and resource routes `rdm serve` mounts at `/`, their forms, templates and assets (also over rdm-html)
├── rdm-ext-agent-config/ # library: the built-in `agent-config` extension — the guide, skills, workflows, agents and plugin tree `rdm agent-config` emits (no operations)
├── rdm-ext-guidance/ # library: the built-in `guidance` extension — a source repository's guidance documents, parsed and selected
├── rdm-ext-citations/ # library: the built-in `citations` extension — the document sections a source repository's code comments cite, found with tree-sitter, and the tour of a change in their order (`rdm tour` and its page)
├── rdm-ext-agents/   # library: the built-in `agents` extension — starts interactive coding agents in tmux, in the background or through the user's editor and finds them again; its records are machine-local, in no plan repo
├── rdm-core/         # library: the shared layer below the extensions — vocabulary and base registry, shared field types and reference grammar, `Document<T>`, config and root resolution, the shared error enum, the mutation seam (over rdm-kernel, re-exporting none of it)
├── rdm-cli/          # binary: CLI porcelain over rdm-host, rdm-core and rdm-kernel (clap); compiles built-in extensions in by cargo feature (`ext-tasks`, `ext-projects`, `ext-search`, `ext-plans`, `ext-runs`, `ext-links`, `ext-roadmaps`, `ext-reviews`, `ext-agent-config`, `ext-models`, `ext-gates`, `ext-worktrees`, `ext-web`, `ext-guidance`, `ext-citations`, `ext-agents`, all default)
├── rdm-server/       # library: the generic HTTP adapter over rdm-host, rdm-core and rdm-kernel (axum), served by `rdm serve`: `/ops`, `/projects/:project/docs`, `/healthz`, and the routes and assets the host's extensions declare; names no extension, and reaches plan data only through the operations of the host its embedder gives it
├── rdm-store-fs/     # library: filesystem Store implementation (atomic writes)
├── rdm-store-git/    # library: git-backed Store implementation (wraps rdm-store-fs)
├── rdm-git/          # library: git primitives, GitSourceRepo, GitWorktreeRepo
├── rdm-transcript/   # library: Claude Code session transcripts — the TranscriptSource port, token accounting, the filesystem reader
└── rdm-devtools/     # repository-only tooling: smoke runs, measurement harnesses, fixtures
```

## Core Is the Source of Truth

Each domain rule lives in the extension crate (`rdm-ext-*`) that owns it, with that feature's business logic, its kinds' typed models and their parsing. `rdm-core` holds only the shared layer that more than one extension must agree on, over the mechanism in `rdm-kernel`: the vocabulary and base registry, the field types and reference grammar kinds share, `Document<T>` and the typed parse, the plan repo's configuration and root resolution, the shared error enum, and the mutation seam with the few operations more than one owner calls. [`extension-architecture.md` § What the shared crates hold, and why](extension-architecture.md#what-the-shared-crates-hold-and-why) lists it module by module, with why each is shared. It declares no kind and re-exports nothing from `rdm-kernel`.

Core does no network I/O, and reads and writes plan documents only through the `Store` trait; the implementations live in separate crates (`rdm-store-fs`, `rdm-store-git`). Its one direct filesystem and environment access is locating the plan repo and resolving configuration (`root` and `config`: `rdm.toml`, the global config, `XDG_*`, `HOME` and the `RDM_*` overrides), carve-out (a) of [`PRINCIPLE-1`](standards/layering.md#principle-1--core-is-the-source-of-truth).

New interfaces — whether an editor integration or a WASM module — build an extension host and dispatch its operations, as the CLI and the server do. They do not duplicate logic, and do not call an extension crate directly.

## The Kernel Boundary

`rdm-kernel` is the mechanism `rdm-core` is built on. It depends on no other rdm crate, so nothing in it can name a domain type.

**In the kernel:** the generic document (`doc::Doc`) and the frontmatter reader and writer (`frontmatter`); the kind registry (`kind`), which says where each kind of document lives, how it is identified, its aliases, reference fields and parts; the `rdm:` link grammar over a registry (`link::parse_in`, `extract_links_in`); the edge table (`edge`); tags over documents of any kind (`tags`); the read-only source-repository port (`SourceRepo`: resolve a revision, read a path, list a directory's files, diff a path), its history extension (`ChangeSource`), its linked-worktree extension (`WorktreeRepo`, `LinkedWorktree`) and its in-memory double (`source`); the `Store`/`VersionedStore` traits, `MemoryStore` and the staging overlay (`store`); the session identity and changeset journal (`session`); and the advisory lock (`lock`).

**Not in the kernel:** every kind rdm ships and every rule about it. Each kind, its declaration and its typed model belong to the extension that owns it, which declares them to the host it is registered on (`rdm_host::Extension::kinds`): `task` to `rdm-ext-tasks`, `plan` to `rdm-ext-plans`, `roadmap` and `phase` to `rdm-ext-roadmaps`, `review` to `rdm-ext-reviews` and `run` to `rdm-ext-runs`. The kind registry's base (`rdm_core::vocabulary::base_registry()`, which declares no kind), the reference grammar and the field types kinds share, the worktree observation vocabulary (`rdm_core::worktree::{WorktreeCheck, WorktreeObservation}`, the data the worktrees and gates extensions exchange), display and config all stay in `rdm-core`, as does resolving whether the `reviewed` gate is enabled; agent-config has moved out, to the `rdm-ext-agent-config` crate, change reviews and their in-memory `ChangeSource` double `MemoryChangeSource` to `rdm-ext-reviews`, search and the backlog report to `rdm-ext-search`, model policy, with the `[models]` config table it reads, to `rdm-ext-models` (core keeps that table only as an opaque value, so rewriting a config file keeps it), the `reviewed` transition gate to `rdm-ext-gates`, and the worktree and review-source policy (the probe over the `WorktreeRepo` port, the review-source pin, the worktree side of a status write, `rdm worktree` and `verify run`) to `rdm-ext-worktrees`.

```
rdm-kernel            (no rdm dependency)
rdm-process           (no rdm dependency)
rdm-host          -> rdm-kernel
rdm-core          -> rdm-kernel
rdm-extkit        -> rdm-host, rdm-core, rdm-kernel
rdm-html          -> rdm-host, rdm-kernel
rdm-ext-*         -> rdm-host, rdm-core, rdm-kernel, rdm-extkit (rdm-ext-agent-config not rdm-kernel; rdm-ext-agents also rdm-process; rdm-ext-runs also rdm-transcript; rdm-ext-web also rdm-html; rdm-ext-worktrees also rdm-git)
rdm-store-fs      -> rdm-kernel
rdm-git           -> rdm-kernel, rdm-process
rdm-store-git     -> rdm-kernel, rdm-git, rdm-store-fs
rdm-transcript    (no rdm dependency)
rdm-cli           -> rdm-core, rdm-host, rdm-kernel, each rdm-ext-* (feature `ext-*`), rdm-server (feature `server`) and the backends
rdm-server        -> rdm-core, rdm-host, rdm-kernel, rdm-html and the backends (no rdm-ext-*, in its tests either: they serve an extension of their own, and the first-party pages' suites are rdm-cli's `tests/web`)
rdm-devtools      -> rdm-core, rdm-host, rdm-kernel, rdm-ext-{models,plans,reviews,roadmaps,runs,tasks}, rdm-transcript and the backends
```

**The extension host.** `rdm-host` sits beside `rdm-core`, over the kernel alone, so it cannot see a domain kind: an extension is written against the same API whether it is compiled in or, later, a separate program. It holds the extension API (`Manifest`, `OperationSpec`, the `Extension` and `Host` traits), the operation registry and dispatcher (`ExtensionHost`), and the built-in `kernel` extension. A first-party extension is an `rdm-ext-*` crate over `rdm-host`, `rdm-core`, `rdm-kernel` and the shared `rdm-extkit` (not an extension), never over another extension crate, compiled into `rdm` behind a cargo feature; every first-party command family is one. The repositories an operation reads beyond the plan repo reach it as workspace ports the adapter attaches. See [`extension-host.md`](extension-host.md).

`rdm-core` re-exports no kernel module. Every crate that names a kernel item (`rdm-extkit`, the CLI, the server, the devtools and every extension) depends on `rdm-kernel` and imports it from there; `rdm-ext-agent-config` names kernel items only in its tests, so it takes `rdm-kernel` as a dev-dependency. `rdm-ext-agents` reads no roadmaps, phases or tasks. Of the plan repo it reads only `rdm.toml`, through the host's store, and only to refuse an editor command there. It depends on `rdm-core` for the user's global configuration, and on `rdm-process` to run an agent's program or the user's editor command with a time limit. The backends implement the kernel's traits and so depend on `rdm-kernel` directly. `rdm-store-fs` depends on the kernel only: it names a document in an error message through the kind registry its caller attaches (`FsStore::with_kinds`, `KindRegistry::label_path`). `rdm-store-git` depends on the kernel, `rdm-git` and `rdm-store-fs` only: it names documents in errors through the registry its caller attaches (`GitStore::with_kinds`), returns merge conflicts as raw paths that the host's `repo.conflicts` operation classifies and words, and leaves the `--format json` documents to the CLI. `rdm-git` depends on the kernel and on `rdm-process`, which runs its commands that must end in time: it implements the kernel's source ports (`GitSourceRepo` for `SourceRepo` and `ChangeSource`, `GitWorktreeRepo` for `WorktreeRepo`) and keeps its own worktree naming, while which plan items exist, which are done and how a review source is chosen live in the worktrees extension (`rdm-ext-worktrees`) over those ports. So all three adapters — `rdm-store-fs`, `rdm-store-git` and `rdm-git` — reach no rdm crate but the kernel, `rdm-process` and each other, and every git process is still built in `rdm-git`.

**Errors.** `rdm_kernel::Error` is a closed enum of what the kernel and its trait implementations raise. `rdm_core::Error` converts each kernel variant into a like-named variant with the same message, so `?` carries a kernel error into core unchanged and the server's exhaustive mapping over `rdm_core::Error` covers it. A kind's view check returns a `ViewError` wrapping its own error; the kernel raises it as `Error::ViewRefused`, and the conversion downcasts it back into the `rdm_core::Error` the check raised.

## The Store Trait

All persistence goes through the `Store` trait: core reads and writes plan documents only through it (its one direct filesystem access is the configuration carve-out [above](#core-is-the-source-of-truth)).

- **`PlanRepo`** (in `rdm-kernel`, `store::repo`) is the plan-repo port: the session's changeset, merges and remotes. It is not generic over `Store`; a store that has one (`GitStore`) offers it through `VersionedStore::plan_repo`.
- **`FsStore`** (in `rdm-store-fs`) provides filesystem storage with atomic writes via temp-file + rename.
- **`GitStore`** (in `rdm-store-git`) wraps `FsStore` and adds git history. A write goes to disk only; a commit is made when a caller asks for one. Remotes, merges and worktrees need `git` on `PATH`.
- **`MemoryStore`** (in `rdm-kernel`) is a first-class in-memory implementation used by all core tests — not a mock.

Staging semantics are built in: `Store::write()` and `Store::delete()` stage changes; `Store::commit()` flushes them atomically. Reads see staged changes before commit (read-your-own-writes).

## Interaction Layers Are Thin Adapters

CLI commands parse arguments with `clap`, dispatch the host operation the command is generated from, and print its output. HTTP handlers extract path/query params and the request body, dispatch host operations — one session of top-level calls per request, each write one call that passes through `pre-write`, `validate` and `post-write` — and render the outputs. The project pages are an extension's (`rdm-ext-web`): the server resolves a request against the routes its host's extensions declare, gives the route's operation the request, and sends what it answers. Neither layer contains business logic.

The server supports content negotiation: `application/hal+json` for API consumers (with `_links` for discoverability), `text/html` for browsers (via Askama templates), and RFC 9457 Problem Details for errors.

## Error Handling

- **`rdm-core`**: hand-written error enums implementing `std::error::Error` + `Display`. Each variant is a matchable domain concept (`ProjectNotFound`, `DuplicateSlug`, `FrontmatterParse`). No `anyhow` or type erasure in the library.
- **`rdm-cli` / `rdm-server`**: use `anyhow` with `.context()` for readable error chains. The server maps each core error variant to an HTTP status code exhaustively.

## Documents Are YAML Frontmatter + Markdown

Every persistent item (roadmaps, phases, tasks, projects) is stored as a markdown file with YAML frontmatter. The `Document<T>` generic wrapper enforces this structure. `Document::parse()` and `doc.render()` are symmetric — round-tripping preserves content.

rdm generates no derived index file. `rdm list --format markdown` produces a browsable snapshot on demand instead — [No generated index](decisions/no-generated-index.md) says why.

## Further Reading

- [Plan data](specs/plan-data/README.md) — the files of a plan repo, their fields, and how changes to them are committed
- [Standards](standards/README.md) — the rules, practices and premises that govern the codebase, one document per topic
- [The `git` command for remotes and merges](decisions/git-command-for-remotes-and-merges.md) — why some git operations run `git` and not a library
