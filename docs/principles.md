# Architectural Principles

This document codifies the architectural principles that govern the rdm codebase. These principles are intended to be enforced — by convention, by tests, by linting, and by automated review.

---

## 1. Core Is the Source of Truth

Each domain rule lives in the extension crate (`rdm-ext-*`) that owns it, with that feature's business logic, its kinds' typed models and their parsing; `rdm-core` holds only the shared layer that more than one extension must agree on, over the mechanism in `rdm-kernel`. **All plan-repo persistence is abstracted behind the `Store` trait** — core never reads or writes a plan document directly, and the storage implementations live in separate crates (`rdm-store-fs`, `rdm-store-git`). CLI and server crates are thin layers that wire a concrete store to an extension host, dispatch its operations and format output.

- **The kernel holds mechanism; core holds the shared layer.** The `rdm-kernel` crate holds the mechanism rdm is built on: generic documents and the frontmatter reader and writer, the kind registry, `rdm:` links, the edge table, tags, the read-only source port, the relocate primitive that moves a document between layouts as one changeset (`rdm_kernel::relocate`), and the store, session and lock machinery. It names no domain kind — no roadmap, phase, task, plan, review or run — and depends on no other rdm crate, so the compiler enforces that boundary. `rdm-core` holds the shared layer that [`docs/extension-architecture.md` § What the shared crates hold, and why](extension-architecture.md#what-the-shared-crates-hold-and-why) lists, and declares no kind: every kind is declared by the extension that owns it (`rdm_host::Extension::kinds`), a host builds on `rdm_core::vocabulary::base_registry()`, and the registry an adapter reads is the one its extension host assembled. Dependencies flow adapters → `rdm-core` → `rdm-kernel`, and `rdm-core` re-exports nothing from the kernel: a crate that names a kernel item depends on `rdm-kernel` and imports it from there. The backends and the git adapter do not reach `rdm-core`: `rdm-store-fs` and `rdm-git` depend on `rdm-kernel` only, and `rdm-store-git` on `rdm-kernel`, `rdm-git` and `rdm-store-fs`. The extension host, `rdm-host`, depends on `rdm-kernel` only, so it cannot see a domain kind; an extension crate (`rdm-ext-*`) depends on `rdm-host`, `rdm-core`, `rdm-kernel` and the shared `rdm-extkit` (glue, not an extension), and never on another extension crate — one extension reaches another only through the host's `call`. Three crates add one non-extension dependency each: `rdm-ext-runs` depends on `rdm-transcript`, `rdm-ext-web` on `rdm-html` (the rendering it shares with `rdm-server`, which depends on `rdm-host` and `rdm-kernel` only), and `rdm-ext-worktrees` on `rdm-git`, for the code-repository compositions behind its local operations (`worktree.add`, `worktree.list`, `worktree.current`, `worktree.remove`, `worktree.prune` and `verify.run`), which the `rdm worktree` and `rdm verify run` commands run. A non-local operation, such as `worktree.status` or `review.source`, still reads git only through the host's workspace ports.
- **A feature moved out of core keeps its domain logic in its extension crate.** Under step 7 of the [extension migration](extension-architecture.md), a feature leaves `rdm-core` whole: its operations, refusals, JSON and rendering live in its `rdm-ext-*` crate, and both its command and its host operations call that crate, so the crate is that feature's one source of truth. Runs and cost were first (`rdm-ext-runs`), then agent-config (`rdm-ext-agent-config`), search with the backlog report (`rdm-ext-search`), the `reviewed` gate (`rdm-ext-gates`), reviews with their anchors and change reviews (`rdm-ext-reviews`), plans (`rdm-ext-plans`), worktrees with the review-source pin and `verify run` (`rdm-ext-worktrees`), tasks with their transitions and merge (`rdm-ext-tasks`), roadmaps and phases with their statuses, ordering, archive, promote, next and tree (`rdm-ext-roadmaps`), links with link check, backlinks and the link migration (`rdm-ext-links`), project source updates and the describe listing (`rdm-ext-projects`), and the tag inventory (`rdm-ext-search`). Each kind's declaration and typed view live in the extension that owns it (`kind`, `model`, `io`: `rdm_ext_tasks`, `rdm_ext_plans`, `rdm_ext_roadmaps`, `rdm_ext_reviews`, `rdm_ext_runs`), the review kind's commit-reference hook among them. The worktree observation vocabulary the worktrees and gates extensions exchange (`rdm_core::worktree`) and the kind-generic status write (`rdm_core::ops::status_write`, whose sibling baseline the item's owner supplies) stay in core. Other extensions read those kinds only through host operations, `PlanItems` or the registry: every other extension reads tasks, roadmaps and phases only through the host's `task.*`, `roadmap.*` and `phase.*` operations, and plans and reviews only through the plans extension's `plan.*` and the reviews extension's `review.*` operations (the gate, `plan show`, `phase show`, `task show`, search, and review start and submit), by the one shared helper `rdm-extkit` carries for reading plan items through the host (`rdm_extkit::items::PlanItems`). Of the extensions, only the reviews extension reads reviews through `list_reviews` and only the plans extension reads plans through `list_plans`; `plans_implementing` stays in `rdm_ext_plans::io` for the repository's devtools. Reading Claude Code's transcripts and accounting for their tokens is not plan data at all, so it lives in `rdm-transcript`, which depends on no rdm crate.
- **What the shared crates hold, and why.** Below the extensions, `rdm-core` (over `rdm-kernel`) holds what more than one extension must agree on. [`docs/extension-architecture.md` § What the shared crates hold, and why](extension-architecture.md#what-the-shared-crates-hold-and-why) lists it module by module, each with the reason it is shared. Each is shared because extension crates never depend on one another, so whatever two of them must agree on lives below them.
- **New interfaces dispatch host operations.** Whether it's a new frontend or a WASM module, a new interface builds an extension host and calls its operations, as `rdm-cli` and `rdm-server` do. It does not duplicate logic, and does not call an extension crate directly: `rdm-server` depends on no `rdm-ext-*` crate.
- **Core has no knowledge of its consumers or its storage backend.** `rdm-core` and `rdm-kernel` must never depend on `rdm-cli`, `rdm-server`, `rdm-store-fs`, or any interaction-layer crate. Dependencies flow strictly downward. Core reads and writes plan data through the `Store` trait, never through concrete I/O types.
- **Formatting belongs in core when reusable.** Display logic that multiple interfaces and kinds need (e.g., `render_numbered_body()`, the label helpers roadmaps and tasks share) lives in `rdm-core::display`. A moved feature's output lives in its extension crate with the rest of the feature (`rdm_ext_roadmaps::display::view`, say). Interface-specific formatting (e.g., terminal colors, HTML templates) stays in the consuming crate.
- **Direct I/O in core and the kernel is confined to two non-plan-data categories.** The `Store` trait abstracts *plan documents*; it was never the seam for machinery that must exist before, around, or outside a store. Core and the kernel therefore touch `std::fs` directly in exactly two cases, and no others:
  - **(a) Locating the plan repo** — `rdm-core/src/root.rs` and global-config resolution. The root has to be resolved before a `Store` can be constructed, so this cannot go through one.
  - **(b) Out-of-band coordination state** — `rdm-kernel/src/session/{lease,journal,process}.rs` and `rdm-kernel/src/lock.rs`. These are records and lock files under `.git/rdm/`, deliberately never committed, whose whole job is to *guard* a store flush, a commit or a discard. Routing them through the store would both stage coordination bookkeeping as plan data and be circular: the tree lock cannot be acquired through the flush it protects.

  Emitting artifacts outside a plan repo, once a third category, is no longer core's: the consumer-repo emitter is the `rdm-ext-agent-config` crate, which writes skill and plugin trees into a *consumer's* source repo. That repo is not a plan repo and has no store. The crate's carve-out is its local operation, `agent-config.emit`, which `rdm agent-config` runs: it writes the generated content with `std::fs` from the adapter's process, then runs the superseded-workflow cleanup (`resolve_superseded_workflows`); its generators return content and touch no filesystem.

  Anything representing plan data goes through the `Store`, without exception. A new direct-I/O module in core or the kernel must fall into one of these two categories and name which one in its module docs; anything else belongs in an I/O crate.

### Why

A single source of truth prevents logic drift between interfaces. When the rules for parsing a phase document or validating a status transition live in one place, every consumer gets the fix or feature automatically. Duplicated logic is a bug waiting to diverge. Keeping plan-data I/O behind the `Store` trait makes the domain logic pure and testable — every test of it runs in-memory with no filesystem setup or cleanup. The carve-outs are drawn narrowly for the same reason the rule exists: each one is machinery a store depends on rather than data a store holds, so pushing it behind the trait would buy no testability and would invert the dependency.

---

## 2. Interaction Layers Are Thin Adapters

CLI commands, HTTP handlers, and any future interaction modes parse input, dispatch host operations, and format output. They contain no business logic of their own.

- **CLI commands are argument parsing + operation calls.** A command is generated from a host operation: its arguments become the operation's input, and the output is printed. If a CLI handler needs an `if` that isn't about argument validation or output formatting, that logic probably belongs in an extension.
- **HTTP handlers are extractors + operation calls.** A route's handler takes path params, query params, and request body; calls host operations through the request's session; and renders their outputs. The server's own are `axum` handlers over any operation and any kind; the project pages' are the operations of the `web` extension, which the server calls as it calls any extension's route. Content negotiation and error-to-status-code mapping (by the error's class) are the handler's only responsibilities.
- **No cross-contamination.** CLI code must never import from the server crate or vice versa. Shared concerns go in an extension's operations, or in core when more than one extension must agree on them.

### Why

Thin adapters are easy to test, easy to replace, and impossible to accidentally couple to a specific interaction mode. If business logic lives in a CLI handler, the HTTP API can't use it without duplication.

---

## 3. I/O Lives Behind the Store Trait

All **plan-repo** persistence in `rdm-core` goes through the `Store` trait. Core never touches `std::fs`, `std::io`, or any concrete I/O type to read or write a plan document. Storage implementations live in dedicated crates outside core.

- **`Store` is the only seam for plan data.** Core reads, writes, and deletes plan documents through this trait — it has no other path to them. The plan-repo port (`PlanRepo`, below) is not generic over `Store`: a store that has one offers it through `VersionedStore::plan_repo`.
- **Implementations are separate crates.** `rdm-store-fs` provides `FsStore` (filesystem with atomic writes via temp-file + rename). `rdm-store-git` provides `GitStore` (wraps `FsStore` and adds git commits). New backends (e.g., S3, SQLite) would be new crates implementing `Store`.
- **Staging semantics are built in.** `Store::write()` and `Store::delete()` stage changes; `Store::commit()` flushes them atomically. Reads see staged changes before commit (read-your-own-writes). This lets core batch mutations without partial writes hitting disk.
- **The traits and the machinery live in the kernel.** `Store`, `VersionedStore`, the plan-repo port (`store::repo::PlanRepo`: the session's changeset, merges and remotes, which `rdm-store-git`'s `GitStore` implements and a store offers through `VersionedStore::plan_repo`), `MemoryStore`, the staging overlay, the session journal and the file locks are in `rdm-kernel`. The backends are still separate crates; they implement the kernel's traits, returning `rdm_kernel::Result`. `rdm-store-fs` depends on `rdm-kernel` only; `rdm-store-git` depends on `rdm-kernel`, `rdm-git` and `rdm-store-fs`, and `rdm-git` on `rdm-kernel` only, so `rdm-store-git` reaches no `rdm-core` at all.
- **`MemoryStore` is a first-class implementation.** The in-memory store in the kernel is not a test mock — it is a complete `Store` implementation with full staging semantics. Core tests use it directly.
- **Store *machinery* is not store *data*.** The §1 carve-outs — repo-root resolution, the `.git/rdm/` session lease/journal, the two lock primitives of `rdm_kernel::lock`, and `rdm-ext-agent-config`'s local operation, which writes a consumer's repo and cleans up its superseded workflows — reach the filesystem directly and are closed to extension without amending this document. The session and lock machinery live in the kernel rather than in a backend crate because more than one backend needs the same behavior and duplicating a concurrency state machine across `rdm-store-fs` and `rdm-store-git` is the failure mode this rule exists to prevent. They are deliberately mechanism-only: no domain types, no plan-document knowledge, no `Store` access. The two lock primitives differ in what not getting the lock means. `lock::FileLock` is the kernel's exclusive file lock, for a section nothing else protects: its caller, the filesystem store's tree lock, refuses the write when it cannot have it. `lock::AdvisoryLock` is a best-effort lock file that only spares the common case a wasted attempt: its caller, the scoped commit, goes on without it, because the compare-and-swap on HEAD underneath is what makes it correct. Both are category (b) of §1.
- **Locks are taken in one order.** The tree lock (`FsStore::lock_tree`), then the store's in-process lock on its root, then a commit's or the journal's own lock. No extension is called, and none is waited for, while any of them is held; an extension's call may take them. So a request's turn with a shared extension process (`rdm-host/src/executable/turn.rs`) comes before all of them. The table of those turns and the edge cache's lock (`rdm_host::EdgeCache`) are held only for a lookup or an update, with nothing taken, read or called meanwhile.

### Why

Keeping I/O out of the library makes core a pure-logic crate: no filesystem assumptions, no cleanup, no platform-specific behavior. Tests run in microseconds against `MemoryStore`. The trait boundary also makes the storage backend a deployment decision — CLI users get git-backed storage, the server gets filesystem storage, and tests get in-memory storage, all without changing a line of business logic.

---

## 4. Tests Observe Behavior; Be Honest About Gaps

Every behavior a test can observe must be covered by automated tests. A test runs the code and observes what it does. Tests never assert that a string is present in or absent from a source, template, prose, or `CHANGELOG.md` file — planted-mutation self-tests do not make such a check evidence of behavior. Regenerating a generated artifact and comparing it to a committed copy is not a text check. A test that breaks on a correct refactor is a defect.

When behavior cannot be exercised (a model following a prompt, the real Claude host runtime, a live account), state the gap where the item's review will see it — e.g. "verified by dogfooding" or "not covered" — rather than writing a vacuous test.

- **Follow TDD.** Write a failing test first, then the minimum code to make it pass, then refactor.
- **Unit tests live next to the code.** Use `#[cfg(test)] mod tests` in the same file. Test internal logic through the module's public interface.
- **Core tests use `MemoryStore`.** Since core's plan-data path is I/O-free, tests of it run against the in-memory `Store` implementation. This makes tests fast, deterministic, and free of filesystem setup/cleanup. No mocking — `MemoryStore` is a real `Store` implementation, not a mock. The §1 direct-I/O carve-outs are the exception, and necessarily so: they test against a `TempDir`, because real filesystem behavior — an interrupted lock holder, a stale lease, a partially written journal — is the thing under test.
- **Integration tests use real artifacts.** CLI integration tests spawn the compiled binary with `assert_cmd`, write to a `TempDir`, and assert on stdout/stderr with `predicates`. Server integration tests start a real TCP listener and make HTTP requests with `reqwest`. These tests exercise the full stack including real filesystem I/O through `FsStore`/`GitStore`.
- **Doctests are encouraged for public API.** Examples in `///` doc comments are compiled and run by `cargo test`. They serve as both documentation and regression tests.

### Why

Tests are the primary defense against regressions. A test that asserts file text in lieu of exercising behavior is vacuous — it confirms the test exists, not that the code works. Core's `Store` abstraction lets unit tests run entirely in-memory — fast and deterministic — while CLI and server integration tests exercise the real filesystem and HTTP stack to catch I/O bugs. TDD keeps the design testable from the start. When behavior cannot be exercised (e.g., a prompt reaching Claude's host runtime, a live user account), stating the gap is more useful than a cheated test — it is an actionable record of what the item's review must cover outside automated tests.

---

## 5. Matchable Error Enums in Core

`rdm-core` uses hand-written error enums that implement `std::error::Error` and `Display`. Errors are matchable — no `anyhow`, no `Box<dyn Error>`, no type erasure in the library.

- **Each error variant is a domain concept.** `Error::ProjectNotFound`, `Error::DuplicateSlug`, `Error::FrontmatterParse` — each variant represents a specific failure mode that callers can match on and handle differently.
- **Display messages are user-facing.** The `Display` impl for each variant produces an actionable message: what went wrong and what the user can do about it. No raw debug output, no backtraces, no implementation details.
- **Consumers add context, not core.** CLI and server crates may wrap core errors with `anyhow::Context` to add interaction-layer details (e.g., "while processing the `roadmap show` command"). Core itself does not use `anyhow`.
- **User-facing errors are actionable.** CLI and server error output must state what went wrong and what the user can do about it. Never surface raw debug output or backtraces by default.
- **HTTP status mapping is mechanical.** The server crate maps each error variant to an HTTP status code and RFC 9457 Problem Details response. This mapping is exhaustive — adding a new variant to the core enum forces the server to handle it. It covers `rdm_core::Error` only: an extension's own errors reach the server, if ever, through the extension host's error classes.
- **An extension crate keeps its own matchable error enum.** A feature moved out of core (`rdm-ext-runs`) declares its refusals as its own enum, wrapping every `rdm_core::Error` it passes on as one transparent variant (`Core`) whose `Display` and `source()` are the core error's, so an error chain prints exactly as it did in core. It maps to an `ExtensionError` through `rdm-extkit`, keeping the code and class each refusal had as a core variant.
- **Kernel errors are their own closed enum.** `rdm_kernel::Error` holds exactly what the kernel raises and what a backend raises through its traits. `rdm_core::Error` converts each kernel variant into a like-named core variant with the same message (`From<rdm_kernel::Error>`, one exhaustive match), so `?` carries a kernel error into core and the server's mapping over `rdm_core::Error` stays exhaustive: a new kernel variant does not compile until the conversion handles it. A view check's refusal crosses the kernel as an opaque `ViewError` (`Error::ViewRefused`), the one type-erased payload, because the kernel cannot name the domain error a check raises; the conversion downcasts it back into the original `rdm_core::Error`.

### Why

Matchable errors let each consumer handle failures appropriately. The CLI can print a helpful message; the server can return the right status code; a library consumer can programmatically recover. Type-erased errors force every consumer into string matching or catch-all handling.

---

## 6. Documents Are YAML Frontmatter + Markdown Body

Every persistent item — roadmaps, phases, tasks, projects — is stored as a markdown file with YAML frontmatter. The `Document<T>` generic wrapper enforces this structure.

- **Frontmatter is typed.** Each item type (`Roadmap`, `Phase`, `Task`) is a struct with `Serialize` and `Deserialize` derives. The YAML frontmatter deserializes into the struct; the markdown body is a separate `String` field.
- **Parse and render are symmetric.** `Document::parse(content)` splits frontmatter from body; `doc.render()` joins them back. Round-tripping preserves content.
- **Every document is read into a generic `Doc`.** `rdm_kernel::doc::Doc` holds the frontmatter as its top-level entries in file order, each kept as its source text, plus the markdown body; it knows no kind and parses no value, and renders a document in rdm's on-disk format back byte for byte.
- **`Document<T>` is a typed view of a `Doc`.** It is parsed from one (`Document::parse`, `Document::from_doc`) and rendered into one (`Document::to_doc`, `Document::render`); the entries `T` does not declare ride along in `Document::unknown`.
- **No derived index exists.** rdm no longer generates `INDEX.md` at all — the `rdm index` command and the per-mutation regeneration it superseded have both been removed (see [`docs/index-removal.md`](index-removal.md)). `rdm list --format markdown` produces a browsable snapshot on demand instead.
- **File layout is declared per kind.** `projects/<name>/roadmaps/<slug>/roadmap.md`, `projects/<name>/tasks/<slug>.md` — the path encodes the hierarchy. Each kind's layouts are declared in the kind registry, `rdm_kernel::kind`: each extension declares its kinds' layouts, and the host assembles the registry; core functions resolve, enumerate and classify paths through it, and consumers never construct paths manually.
- **Identity never encodes order.** A document's stem is its identity; a phase's number lives only in its `phase:` field, and nothing derives a number from a stem (the phase kind's legacy alias strips a `phase-<n>-` prefix only to find a bare file).

### Why

Markdown with YAML frontmatter is human-readable, diff-friendly, and git-native. Typed frontmatter catches schema errors at parse time rather than at use time. A conventional file layout means the filesystem *is* the database — no separate index to keep in sync (INDEX.md was a convenience view, not a source of truth; that framing is what motivated removing it as a generated artifact entirely — see [`docs/index-removal.md`](index-removal.md)).

---

## 7. Status Enums Encode Valid Transitions

Status types (`PhaseStatus`, `TaskStatus`) are enums with `Display` and `FromStr` implementations. Valid transitions are enforced — terminal states cannot be exited.

- **Kebab-case serialization.** Statuses serialize as `"not-started"`, `"in-progress"`, `"done"` — matching the YAML frontmatter convention. Use `#[serde(rename_all = "kebab-case")]` for consistency.
- **Terminal states are documented.** `done` and `wont-fix` are terminal for tasks; `done` and `wont-fix` are terminal for phases. The roadmaps extension (`rdm-ext-roadmaps`) enforces these constraints for phases, and the tasks extension (`rdm-ext-tasks`) for tasks; each owns its kind's status and transition logic.
- **FromStr errors are actionable.** An invalid status string produces an error message listing all valid options, not just "parse error."

### Why

Encoding status rules in the type system prevents invalid states from being representable. A phase cannot be "done" and then moved back to "in-progress" without the system explicitly allowing it. This is cheaper to enforce at the type level than with runtime checks scattered across the codebase.

---

## 8. Public API Is Fully Documented

`rdm-core` and `rdm-kernel` enforce `#![warn(missing_docs)]`. Every public type, function, method, and module has a doc comment.

- **`# Errors` is required on `Result`-returning functions.** List each error variant and when it occurs. This is the function's contract with its callers.
- **`# Panics` is required if the function can panic.** Describe the conditions. Callers need to know what invariants they must uphold.
- **`# Examples` are encouraged on public entry points.** Doctests serve as both documentation and regression tests.
- **`# Safety` is required on any `unsafe fn`.** Document the invariants the caller must uphold.
- **Prefer self-documenting signatures.** Descriptive parameter names and newtypes are better than `# Arguments` sections. If the type signature tells the story, don't repeat it in prose.

### Why

`rdm-core` is a library. Its public API is a contract. Undocumented functions force consumers to read the implementation to understand behavior, error conditions, and edge cases. `warn(missing_docs)` makes documentation a compile-time requirement, not an afterthought.

---

## 9. Module Public API via Re-exports

`rdm-kernel`'s `lib.rs` re-exports its main types. `rdm-core` re-exports nothing: its public modules are its API, and consumers import from them (`rdm_core::config`, `rdm_core::model`, `rdm_core::ops`, …). `rdm-core` re-exports nothing from `rdm-kernel` either: a crate that names a kernel item imports it from `rdm_kernel`.

- **Import from the owning module.** A domain type lives in the crate that owns it — `Roadmap` and `Phase` in `rdm-ext-roadmaps`, `Task` in `rdm-ext-tasks` — and a shared one in its `rdm-core` module: consumers write `use rdm_core::model::Priority`, not a crate-root path.
- **Module names are API.** Moving a public item between `rdm-core` modules changes its consumers' imports, so a move is a deliberate API change.
- **Keep re-exports intentional.** Only export types that are part of the crate's public API. Internal helpers remain `pub(crate)` or private.

### Why

Consolidated re-exports make the crate easier to use, reduce import churn when internals are reorganized, and make the public API surface visible at a glance in `lib.rs`. When every import goes through the crate root, it's straightforward to audit what's exposed.

---

## 10. No Unsafe Without Safety Comments

`unsafe` blocks and functions require a `// SAFETY:` comment explaining the invariant that makes the usage sound. Prefer safe alternatives.

- **Justify, don't just annotate.** The safety comment must explain *why* the invariant holds, not just restate the requirement. "SAFETY: the pointer is non-null" is insufficient; "SAFETY: `alloc()` returns a non-null pointer or panics, so this pointer is guaranteed non-null" is acceptable.
- **Prefer safe alternatives.** If a safe API exists that accomplishes the same goal with acceptable performance, use it. `unsafe` is a last resort, not an optimization shortcut.

### Why

`unsafe` is Rust's escape hatch from the borrow checker and type system. Every `unsafe` block is a promise that the programmer has verified an invariant the compiler cannot check. Without a comment explaining that verification, the promise is unauditable.

---

## 11. Content Negotiation at the HTTP Boundary

The server crate and the web extension serve multiple representations of the same resource based on the `Accept` header: a route declares the media types it answers in, and the server picks one of them. Clients get the format they need without separate endpoints.

- **HAL+JSON for API consumers.** `application/hal+json` responses include `_links` for discoverability and `_embedded` for related resources. Clients navigate the API through links, not hardcoded URL patterns.
- **HTML for browsers.** `text/html` responses render Askama templates. The same handler serves both formats — no separate "API" and "web" route trees.
- **RFC 9457 Problem Details for errors.** Error responses use `application/problem+json` with `type`, `title`, `status`, and `detail` fields. This gives API consumers structured, parseable errors instead of raw strings.

### Why

Content negotiation lets one URL serve multiple consumers. A browser and a CLI tool can both `GET /projects/rdm/roadmaps` and receive the representation they understand. This eliminates URL proliferation and keeps the API surface small.

---

## 12. Workspace Dependency Management

All crate dependencies are declared in the workspace root `Cargo.toml` under `[workspace.dependencies]`. Individual crates reference them with `dep.workspace = true`.

- **Versions are pinned once.** A dependency's version appears in exactly one place — the workspace root. Individual crates inherit it. This prevents version skew between `rdm-core`, `rdm-cli`, and `rdm-server`.
- **Features are specified at the usage site.** If only one crate needs `serde/derive`, that crate activates the feature. The workspace root declares the base dependency; crates add features as needed.
- **Optional dependencies use feature flags.** If `rdm-server` becomes optional for CLI-only users, it is gated behind a cargo feature flag. Users who don't need the server skip its dependency tree entirely.
- **First-party extensions are cargo features of the binary crate.** Each built-in extension crate is an optional dependency of `rdm-cli` behind its own feature (`ext-tasks`, `ext-projects`, `ext-search`, `ext-plans`, `ext-runs`, `ext-links`, `ext-roadmaps`, `ext-reviews`, `ext-agent-config`, `ext-models`, `ext-gates`, `ext-worktrees`, `ext-guidance`), each on by default, so the default build is still one binary with nothing to install.

### Why

Centralized dependency management prevents the "works on my crate" problem where two crates in the same workspace use different versions of the same library. It also makes dependency auditing (`cargo deny`) straightforward — there's one place to check.

---

## 13. Conventional Commits and Changelogs

Every commit follows the [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) format. Every user-facing change gets a changelog entry.

- **Commit format: `type(scope): description`.** Types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`. Scopes: `core`, `cli`, `server`, or omit for cross-cutting.
- **Changelog follows Keep a Changelog.** An `[Unreleased]` section collects pending changes. Categories: Added, Changed, Deprecated, Removed, Fixed, Security. Entries move to a versioned section on release.
- **The entry lands in the same commit as the change.** A user-facing change and its changelog entry are one commit — entries are never deferred to a follow-up or batched at release time.
- **Commits tell *why*, not *what*.** The diff shows what changed. The commit message explains the motivation.
- **Entries describe changes from a user's perspective.** What can users now do? What was fixed? Describe outcomes, not implementation details.
- **No test, harness, or CI step may assert on `CHANGELOG.md`.** Never assert that `[Unreleased]` contains a word, names a file, or describes a feature; never assert it is co-staged with a code change; never write a planted-mutation self-test over the changelog body. Release automation moves the whole `[Unreleased]` body into a versioned section, so any such check goes red on `main` the moment a release lands. The changelog rule is enforced by review, not by a gate. Assert on the code or the emitted artifact, never on the prose describing it.

### Why

Structured commits enable automated changelog generation, semantic versioning, and bisect-friendly history. A developer reading `git log` can quickly understand the intent behind each change without reading the diff. Entries are kept current by review and developer discipline. A test over changelog prose goes red on `main` the moment a release moves `[Unreleased]` into a versioned section, blocking the release — the very failure this rule exists to prevent.

---

## 14. No Guards Verifying Something Else Is Still True

A gate that only confirms a value already fetched or a guard keeping hand-written prose in sync with code is a form of vacuous test. Two specific shapes are banned.

- **One:** a second read across an agent boundary to confirm a value already fetched elsewhere. The value was authoritative at the first read. A concurrent change will expose the gap in the same way whether the check exists or not — it is pretense of protection rather than the real thing.
- **Two:** a guard that keeps hand-written prose (comments, documentation, type annotations) in sync with code. Stale prose is accepted and the project learns from practice; a defect that results from it is a real bug and belongs in the backlog as a task, not hidden in a test.
- **Exception:** regenerating a generated artifact (e.g. a skill template, a plugin tree, golden JSON snapshots in `tests/golden/`) and comparing it to the committed copy is **not** this pattern. The regeneration runs the generator function — exercising behavior per §4 — and the comparison is the assertion, not the guard. A `--check` drift gate is valid.

### Why

Guards that re-read a value betray a false premise — that a second read is cheaper or more reliable than the first. Hand-written-prose guards are pretense that stale docs are worse than a brittle test; the test breaks on every refactor that doesn't touch the prose, and the prod bug happens anyway. Learning from defects (including documentation defects) is the right response; encoding the prose state in a test is not.

---

## 15. Acceptance Criteria Are Satisfiable from the Artifacts

Acceptance criteria never require a future human-driven run outside the work unit. Everything needed to verify the criterion is either (a) the code, tests, or documentation the work produces, or (b) something already in the repo before the work starts.

### Why

An AC that requires a human to follow steps after the work lands is a hidden acceptance gate, not a way to verify completion. It delays signoff and is easy to forget. If an AC requires manual verification, the work isn't done.

---

## 16. Nothing Is Built for the rdm Repo Alone

If it isn't shipped in the same unit of work, it isn't built. This applies to features the repo uses but does not ship: dogfood-only workflows, unpublished skill or agent definitions, and autonomous-lane engines. **Tests, generators, and CI verification harnesses that exercise the shipped code are not covered by this rule.**

### Why

Dogfood-only work rots into hardcoded forks that diverge from the shipped path. Building twice — once for internal use and once for distribution — is a recipe for drift. Ship early, use what's shipped, and iterate on one codebase.
