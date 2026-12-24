# Extension architecture: a document kernel and everything else

Status: **design accepted, backed by a spike**. Nothing here is implemented on
`main`. The spike code is on branch `spike/extension-kernel` (see
[Spike findings](#spike-findings)). The operator's decisions (2026-12-09) are
recorded in [Decisions](#decisions). Where a decision differs from what the
spike recommended, the design sections follow the decision; the spike findings
are left as written, as evidence.

## Goals and non-goals

**Goals**

- The kernel knows documents, kinds, links, tags and changesets. It does not
  know what a task, a status, a review or a gate is.
- An extension can add document kinds, add fields to kinds it does not own,
  add operations (which become CLI commands and HTTP endpoints), subscribe to
  events (including one that can refuse a write), and contribute UI.
- The same extension API runs two ways: compiled into the `rdm` binary, or as
  a separate executable.
- `rdm` stays one binary with no runtime dependencies for everything that is
  first-party today.
- Existing plan repos load unchanged, byte for byte where rdm does not write.
  The one deliberate format change is that reference fields are written as
  full `rdm:` links (decision 4); bare slugs are still read.
- The migration is a sequence of steps that each leave behaviour identical,
  apart from that change of reference spelling.

**Non-goals**

- A graph command, endpoint or traversal in the kernel.
- WASM extensions (deferred; nothing here blocks them).
- Sandboxing executable extensions. An enabled executable runs with the
  user's authority. Trust is a yes/no decision, made by the user.
- Porting the `Done:` commit-directive machinery. It is retired, and the
  `retire-done-lines` roadmap deletes the leftover code
  (`rdm-core/src/hook.rs`, `rdm hook post-merge|post-commit|done-line`, the
  Emacs offer). `vocabulary::is_reserved_roadmap_slug`, which only exists to keep
  `task/<slug>` unambiguous inside a `Done:` line, goes with it.

## Naming

"Plugin" already means the Claude Code plugin under `plugins/rdm`. "Hook"
already means git hooks and `.claude/hooks`. Neither word is used below.

| Term | Meaning |
|---|---|
| **kernel** | The document, kind, link and changeset machinery. Proposed crate: `rdm-kernel`. |
| **host** | The kernel plus the registries and transports that load and call extensions. |
| **extension** | A unit that contributes kinds, fields, operations, event subscriptions and UI. |
| **built-in extension** | An extension compiled into the binary, behind the Rust trait. |
| **executable extension** | An extension that is its own program, spoken to over stdio. Binary name convention: `rdm-ext-<name>`. |
| **manifest** | What an extension declares about itself at `initialize`. |
| **kind** | A document type: path layout, ID shape, schema, reference fields. |
| **field contribution** | A field one extension adds to a kind another extension owns. |
| **operation** | A named, schema-described unit of behaviour. A CLI command and an HTTP endpoint are two views of one operation. |
| **event** / **subscriber** | A point in the write path the host announces, and an extension listening to it. |
| **slot** | A named place in a page where extensions contribute a fragment. |
| **edge** | One link from a document (or a place inside it) to a target. |

## The kernel boundary

**In the kernel**

- `Store` and `VersionedStore` (`rdm-kernel/src/store/mod.rs`), the filesystem
  and git backends, the overlay, staging, the flush precondition, the advisory
  lock, sessions and the per-session changeset journal. These are already
  mechanism-only ([`PRINCIPLE-3`](standards/layering.md#principle-3--io-lives-behind-the-store-trait))
  and move as they are.
- **The plan-repo port** (`rdm-kernel/src/store/repo.rs`): `PlanRepo`, the
  plan repo's version control beyond its documents — the session's
  changeset, merges and remotes — with the file-status report types it
  returns. A store offers it through `VersionedStore::plan_repo`; the git
  backend implements it.
- **Generic documents.** Frontmatter kept as an ordered mapping plus a
  markdown body, read and written by the existing `frontmatter` module.
- **Projects** as the scope documents live in.
- **Tags** (decision 5). Every document of every kind may carry `tags`. The
  kernel owns the field, its normalisation (as rdm normalises tags today:
  trim each tag, drop empty ones, de-duplicate keeping the first; lowercase
  kebab-case is the tagging convention, not a rule the kernel enforces), and
  tag filtering on `list`. Tag-management operations (rename, list in use) are
  kernel operations too. This is the one piece of domain vocabulary admitted
  to the kernel, because nearly every extension would otherwise depend on a
  tags extension.
- **The kind registry.** For each kind: path templates, an ID template, a
  schema, and which fields hold references.
- **Links.** `rdm:<kind>/<id>` for documents, and the existing source-repo
  forms `rdm:src/<path>[@rev][#L..]`, `rdm:src/<path>.md[@rev]#<heading>` and
  `rdm:src@<sha>`. The kernel extracts edges from bodies and from declared
  reference fields.
- **The edge table.** A bulk, filterable read of every edge in a project. This
  is wider than the hypothesis ("what does X link to / what links to X"); see
  [finding 1](#1-backlink-queries-alone-are-not-enough-for-a-graph-extension).
- **A read-only source-repository port** (resolve a revision, read a blob,
  diff two revisions). Code links cannot be checked without it, and change
  reviews anchor against it.
- **The operation registry, the event dispatcher, and the two transports.**
- **Validation of a changeset** against the registered schemas, and delivery
  of the `validate` event before the flush.

**Not in the kernel**

Roadmaps and phases, tasks, plans, statuses and transitions, reviews and
anchors, gates, search, runs and cost reports, agent-config, model policy, the
backlog signals, the HTTP server, the HTML UI, and any graph
traversal, ordering or cycle detection.

`rdm-core` is about 63k lines today. A rough cut by module puts the kernel at
10–15k of them; the rest is extension material. That estimate is from file
sizes, not from an attempted extraction.

```
            ┌──────────── adapters (generic) ────────────┐
            │   CLI        HTTP+HTML                     │
            └──────────────────┬─────────────────────────┘
                               │ operations, slots
┌──────────────────────────────┴──────────────────────────────┐
│ host: operation registry · event dispatcher · UI registry   │
│   built-in transport (trait)   │  executable transport      │
│   roadmaps tasks reviews ...   │  rdm-ext-acme-dag ...      │
├─────────────────────────────────────────────────────────────┤
│ kernel: documents · kinds · links/edge table · changesets   │
│         Store (fs, git, memory) · sessions · source port    │
└─────────────────────────────────────────────────────────────┘
```

## The extension model

### Kinds

A kind declares where its documents live, how an ID maps to a path, what its
frontmatter must look like, and which fields are references.

```json
{ "name": "phase",
  "id": "{roadmap}/phase-{n}-{slug}",
  "layouts": ["projects/{project}/roadmaps/{roadmap}/phase-{n}-{slug}.md",
              "projects/{project}/archive/roadmaps/{roadmap}/phase-{n}-{slug}.md"],
  "schema": { "required": ["phase", "title", "status"] } }
```

- **Layouts are templates over path segments.** The spike read today's
  roadmap, phase, task, plan and review layouts with nothing else, including
  the archive location as a second layout of the same kind.
- **Ordered containment is a reference field, not a kernel concept.** A
  roadmap's `phases:` list is declared as a reference with relation
  `contains`. Under decision 4 its entries are written as full links
  (`rdm:phase/<roadmap>/<stem>`); the kind still declares a relative template
  (`phase/{id}/{value}`) so bare stems in existing files resolve. List order is
  the order. The kernel needs no notion of parent and child beyond that.
- **Kinds need presentation roles.** Generic views (a default document page,
  search results, a list table) need to know which field is the title, which
  is the status, and whether the kind is searchable at all (run records are
  not). These are declared on the kind.
- **Kinds need aliases.** `phase/<roadmap>/<stem-or-number>` accepts a number
  and a legacy `phase-<n>-<slug>` stem. The kind declares each as an alias
  form — `u32` (the number, matched against a frontmatter field) and
  `numbered-prefix` (a stem whose `<prefix><digits>-` is stripped to find a
  bare file, the exact stem winning) — and the kernel resolves it to the
  canonical ID before anything else sees it. Whether a path is where a
  document of a kind is stored is the registry's `holds`, so `roadmap.md`
  beside the phases is never taken for one.

### Field contributions

This is the piece the hypothesis did not have, and the DAG extension
(migration step 6) needed it first. It has landed; see
[`extension-host.md`](extension-host.md) § "Contributed fields".

```json
{ "kind": "task", "field": "acme_blocks",
  "schema": { "type": "array", "items": { "type": "string" } },
  "reference": { "rel": "blocks" } }
```

- A contributed field's name begins with the first word of the extension's
  name (`acme_…` for `acme-dag`). The host refuses to register an extension
  whose field is the kind's own or an earlier extension's.
- A contribution names one kind. There is no `"*"`: a field on every kind
  could collide with any of them, and none has been needed.
  Tags are not one: they are a kernel field (decision 5).
- **A value is checked when a write changes it**, never otherwise. A value
  edited by hand, or left by an older version of the extension, cannot then
  make a document unwritable; removing the field is always allowed.
- **A contributed reference field holds full `rdm:` URIs**, so its
  `reference` has no template for a bare value. If the reference-typing lived
  only in the contributing extension's manifest, the edge table would change
  depending on which extensions are installed: remove the DAG extension and
  its edges would silently vanish from every backlink answer. The kernel
  extracts an edge from any frontmatter string that is an `rdm:` URI,
  declared or not, so edges are a property of the repository, and `rdm
  backlinks` lists them. The declaration only adds the relation name.
- **Every reference field is written as a full link (decision 4)**, the
  first-party `phases` and `dependencies` included. Bare slugs in existing
  files are still read, through the kind's relative template, and are
  rewritten as links the next time rdm writes the document. `rdm migrate
  links` rewrites a whole repo in one changeset for anyone who wants it done
  at once.

### Operations

```json
{ "name": "graph.show", "summary": "Dependency graph with a topological order",
  "input":  { "type": "object", "required": ["project"], "properties": { … } },
  "output": { "type": "object", "properties": { … } },
  "mutates": false }
```

- Names are `<group>.<verb>`. The group is the CLI subcommand.
- **One top-level operation is one changeset.** Every write any extension
  makes while it runs is staged in the same store; nothing reaches disk until
  the operation returns and validation passes; any failure discards all of it.
- An extension calls another extension's operation only through the host
  (`host/call`). The host refuses a call into an extension that is already on
  the call stack.
- The kernel's own queries (`doc.list`, `link.to`, `link.from`) are
  operations too, and so are `commit` and `status`: the host's own `repo`
  operations (`repo.commit`, `repo.status` and the rest), which the host
  serves at top level only, so the adapters have one thing to render.
- An operation's input schema carries **adapter hints** (which properties are
  positional on the CLI, which take their default from an environment
  variable, which is the document body). Hints are advisory; a transport that
  ignores them still works.
- An operation's result carries **warnings**: problems it worked around
  (a `[models]` key it does not know and ignores), each a namespaced code
  and a message. An extension records one through the host (`Host::warn`),
  never on stderr; the host gathers every warning of the top-level call,
  nested calls' included, and returns them once to the outermost caller,
  which an adapter prints (the CLI on stderr, or in its JSON document). A
  failure drops them with the rest of the call.

### Events

The hypothesis named `pre-write`, `post-write` and `post-commit`. The spike
recommended replacing `pre-write` with a per-changeset `validate`. Decision 2
keeps both grains:

| Event | When | Can refuse? | Payload |
|---|---|---|---|
| `pre-write` | As each document is staged, before the next write of the operation | **Yes** | That one document, old and new, plus the operation's name, caller and context |
| `validate` | Once per top-level operation, after all writes are staged, before the flush | **Yes** | The whole changeset: old and new for every document, plus the operation's name, caller and context |
| `post-write` | After the flush (rdm's "staged") | No | The changeset |
| `post-commit` | After the changeset is committed to git | No | Commit id and paths |

`pre-write` has hard limits, because of what
[finding 4](#4-a-per-document-pre-write-is-the-wrong-grain) showed:

- It sees one document. Related documents the same operation writes may not be
  staged yet, so a `pre-write` subscriber must not check rules that span
  documents. Those belong in `validate`.
- It is not delivered for a write the subscribing extension is itself making;
  that write is already on the call stack.
- It costs a round trip per document for an executable subscriber, so it is
  for cheap field-level checks. Anything else should subscribe to `validate`.

Rules:

- Subscriptions name kinds. A subscriber is only woken for a changeset that
  touches one.
- All `pre-write` and `validate` subscribers run, in dependency order then by name. The
  caller gets every refusal, not just the first.
- A refusing subscriber (`pre-write` or `validate`) that is unavailable, times out or crashes
  **refuses** the write. `post-*` failures are reported and do not undo
  anything.
- A subscription says whether it wants full documents or only references and
  changed field names. Shipping every old and new body is the dominant cost of
  an external subscriber (see [measurements](#measurements)).

### UI contributions

*Built* (`split-server-and-ui` phase 2): an extension declares HTTP routes and
assets in its manifest, `rdm serve` mounts them under `/x/<extension>/`, and
a route may be the canonical page of a kind of document, which every other
page then links to. The first-party pages are such an extension, `web`. See
[HTTP routes and assets](extension-host.md#http-routes-and-assets).
*Built* (`extension-ui-and-dag` phase 2): the [slots](extension-host.md#slots)
below, and [extension pages](extension-host.md#extension-pages), which are
routes with a title, wrapped in the base layout and listed in the navigation.
Per-kind renderers, as proposed below, are not built.

- **Slots.** Named places in first-party pages: `task.aside`,
  `phase.aside`, `roadmap.header`, `nav`, `search.result`. An extension
  returns an HTML fragment for a slot and a context (`project`, `kind`, `id`).
- **Pages.** An extension declares a path and a title. The host mounts it
  under `/x/<extension>/<path>`, wraps the returned fragment in the base
  layout, and adds it to the navigation.
- **Per-kind renderers.** A kind with no first-party page gets a generic one
  (title, frontmatter table, rendered body, backlinks). An extension may
  replace the main region for a kind it owns.
- **Assets.** An extension serves its own JS and CSS under
  `/x/<extension>/…`, at the paths its manifest declares.

## Transports

Both transports implement one Rust trait. The spike's version of it:

```rust
pub trait Extension {
    fn manifest(&mut self) -> R<Manifest>;
    fn call(&mut self, op: &str, input: Value, host: &dyn Host) -> R<Value>;
    fn event(&mut self, ev: &Event, host: &dyn Host) -> R<()>;
    fn render(&mut self, slot: &str, ctx: &Value, host: &dyn Host) -> R<Option<String>>;
}
pub trait Host {
    fn list(&self, project: &str, kind: &str) -> R<Vec<Doc>>;
    fn get(&self, project: &str, kind: &str, id: &str) -> R<Option<Doc>>;
    fn put(&self, doc: Doc) -> R<()>;
    fn edges(&self, project: &str, from: Option<&str>, to: Option<&str>) -> R<Rc<Vec<Edge>>>;
    fn call(&self, op: &str, input: Value) -> R<Value>;
}
```

The real `Host` also needs versioned reads (`get` at a revision), delete and
relocate, the source port, and a simple field predicate on `list`.

**Built-in.** A crate implements `Extension` and is linked into `rdm`. First
party extensions are cargo features of the binary crate, so the default build
is still one binary with nothing to install.

**Executable.** Newline-delimited JSON-RPC 2.0 on the child's stdin and
stdout. The pipe is bidirectional: while the host waits for the answer to
`op/call`, the child sends `host/list`, `host/edges`, `host/put` or
`host/call` and the host answers inline.

The table below is the spike's sketch. The normative list of methods, with
each one's schema and the protocol version, is
[`extension-protocol.md`](extension-protocol.md): one `host/*` method per
`Host` method, and `ui/render`, `ui/asset` reserved.

| Direction | Methods |
|---|---|
| host → extension | `initialize`, `op/call`, `event`, `ui/render`, `ui/asset` |
| extension → host | `host/list`, `host/get`, `host/put`, `host/edges`, `host/call` |

- EOF on stdin is the shutdown signal.
- stdout belongs to the protocol. Diagnostics go to stderr.
- Every call has a deadline. A child that misses it is killed.
- **"Long-running" is only true under the server.** A CLI
  invocation starts the child, uses it, and ends. The spike measured 1.25 ms
  for that with a small native binary. An interpreted extension will cost more;
  that was not measured.
- **Manifests are cached**, keyed by the executable's path, size and mtime.
  With a cached manifest, `rdm task list` does not start the DAG extension at
  all; `rdm graph show` starts it on demand. The cache also means a broken
  extension cannot break `rdm --help`.

## Dependencies and versioning between extensions

- A manifest states `api` (the host protocol version) and `requires` (other
  extensions, by name and semver range). The host refuses to register an
  extension whose requirements are not met, and registers in dependency order.
  The dependency graph must be acyclic.
- **No Rust crate dependencies between extension crates.** A first-party
  extension that wants a typed API to another publishes a thin client that
  wraps `host.call`. Otherwise the built-in path grows couplings the
  executable path cannot have, and the two transports stop being the same API.
- Operation schemas are the compatibility contract. Adding an optional input
  or an output field is compatible. Removing or retyping one is a major
  version.
- The host API is versioned separately from rdm releases.

## Trust

- The repository's `rdm.toml` may **declare** extensions:
  `[extensions.required] acme-dag = "^0.1"`. It can never name a path or a
  command.
- Only user or global config, or `rdm ext trust <name> --path <exe>`, makes an
  executable runnable. Trust is pinned by path, not by content hash
  (decision 9): an upgrade delivered through the user's own distribution
  needs no re-trust, and the path's file permissions are the boundary. `rdm-ext-*` binaries on `PATH` are never picked up
  automatically.
- **Required but not available refuses everything (decision 7).** If the
  repo's `rdm.toml` requires an extension that this machine does not have, or
  has not trusted, every rdm command on that repo fails, reads included. The
  error names each missing extension, the version range required, and the
  `rdm ext trust` command that would satisfy it. The `rdm ext` commands are
  exempt, so the way out always works. Skipping a veto silently would make
  every gate optional.
- A contributed field whose extension is absent is preserved and not
  validated.
- For the server, "the user" is whoever runs the server process.
- The spike stood in for all of this with an environment variable. It proves
  the plumbing, not the policy.

## UI composition

This section is the proposal slots and pages were built from. What is built is
described in [Slots](extension-host.md#slots): the page's operation asks the
host, `Host::fragments`, which calls an ordinary operation of each extension
that fills the slot, and an extension that fails leaves a notice.

The server keeps askama for first-party pages. A slot is a string the handler
fills before rendering:

```
handler:  aside = host.render_slot("task.aside", ctx)   // Vec<(extension, html)>
template: {% for (ext, html) in aside %}<div data-ext="{{ ext }}">{{ html|safe }}</div>{% endfor %}
```

The spike produced exactly this shape from the executable DAG extension, for a
slot on the task page and for a page of its own.

Points that need care:

- **Fragments are trusted HTML.** An enabled extension can already run code as
  the server's user. Sanitising its output would be theatre. The
  [trust documentation](extension-host.md#trust) says so.
- **Interactivity.** A DAG view needs script. Extensions get an asset route
  and fragment endpoints under their own prefix; the existing draft-panel
  fragment is the precedent.
- **HAL and content negotiation**
  ([`PRINCIPLE-11`](standards/http.md#principle-11--content-negotiation-at-the-http-boundary))
  are not derivable from operation schemas. Proposal: every kind gets generic `GET /docs/<kind>/<id>`
  and every operation `POST /ops/<name>`, in both JSON and HTML. The existing
  resource routes stay as a mapping table owned by the first-party web
  extension, so current API clients do not change.
- **Emacs** talks to the CLI's JSON and is unaffected while the CLI surface is.

## Plan-repo compatibility

- Layout templates reproduce today's paths. The spike enumerated roadmaps,
  phases, tasks and reviews in a repo created by the real `rdm`.
- A generic parse and re-render of every document in that repo, through rdm's
  own `Document` and `frontmatter` code, was byte-identical (8 of 8).
- `project.md` and `rdm.toml` stay kernel-owned.
- Old and new binaries will share repos during the migration. That constrains
  schema changes to additive ones, and it is why field preservation has to
  land before anything else: an old binary must not strip a new one's fields.

## Paper modelling: today's features as extensions

| Feature | Kinds | Field contributions | Operations | Events | Where it strains |
|---|---|---|---|---|---|
| **Roadmaps + phases** | `roadmap`, `phase` | — | `roadmap.*`, `phase.*`, `promote`, `archive` | `validate` (status transitions) | Archive and promote **move** documents between layouts, through the kernel's relocate primitive (`rdm_kernel::relocate`), which stages a move as one changeset. Phase renumbering changes IDs and so breaks inbound links. |
| **Tasks** | `task` | — | `task.*` | `validate` | Clean. The spike built a minimal version. |
| **Tags** | — | — | — | — | Kernel facility (decision 5). Every list operation can expose `--tag` without a dependency. |
| **Plans** | `plan` | — | `plan.*` | `validate` | `implements` is already an `rdm:` URI. Clean. |
| **Reviews** | `review` | — | `review.*` | `validate` | The most demanding. Comments are addressable parts of a document, so an edge needs a "where inside" locator. `target` is a structured mapping, not a string. Text-quote anchors need versioned reads at `created_commit`. `change/<sha>` targets and `file-quote` anchors need the source port to read blobs and diffs. |
| **Gates** | — | `gate_override` on `phase`, `task` | `gate.check` | `validate` on `phase`, `task` | Needs three things a bare veto does not give: the operation's context (who, with what override reason), a way to add an input to someone else's operation (`--override-gate` on `phase update`), and the worktree probe. Must fail closed when absent. |
| **Plan-review status** | — | — | — | — | The `needs-plan-review` tag stamp is already retired (`plan_review` is a tolerated dead key). What remains is plan `status` and the gate's precondition (a). Nothing to port. |
| **Search** | — | — | `search` | — | Needs presentation roles on kinds (title, status, searchable). Extension fields are searchable only if the kind or the contribution says so. Works over a bulk `list`; no index. Landed in `rdm-ext-search`: search reads the `searchable` role (step 7). |
| **Runs / cost** | `run` | — | `run.*`, `cost.report` | — | Reads Claude Code transcripts outside the store. Self-contained; a good first extraction. |
| **agent-config** | — | — | `agent-config.emit` (local) | — | Writes into a consumer's repo, not the plan repo. Its CLI guide's command reference is the adapter's, which knows which command runs each operation, and is supplied to the operation in the call context. |
| **Model policy** | — | — | `model.resolve`, `model.show`, `model.agents`, `model.step` | — | Owns the `[models]` config table, which core must still carry opaquely so config rewrites keep it. Runs and agent-config need the policy too and reach it through the host (`model.step`, `model.agents`). The difficulty→tier default and the tier and effort vocabulary stay with the phase and run fields. Landed in `rdm-ext-models` (step 7). |
| **Guidance** | — | — | `guidance.list`, `guidance.show` | — | Selects a project's guidance documents by stage, reviewer and path. The documents live in the source repository, so they are no kind; they are read at one revision through the source port, which lists files since API `0.1.9`. Landed in `rdm-ext-guidance`; see [`guidance.md`](guidance.md). |
| **Citations** | — | — | `citation.to`, `citation.from`, `citation.list`, `tour.show`, `tour.page` | — | Finds the document sections a project's code comments cite, and shows a change in their order. Both ends are in the source repository, so it adds no kind and no edge; it reads one revision through the source port, and two for a tour, whose files it compares itself. A tour asks the worktrees extension for an item's range by the name of its operation, `review.source`. What a language's comments and items are is a definition behind an interface, tree-sitter for the one shipped (Rust). Landed in `rdm-ext-citations`; see [`citations.md`](citations.md) and [`tours.md`](tours.md). |
| **Agent sessions** | — | — | `agent.launch`, `agent.list`, `agent.focus`, `agent.stop`, `agent.register`, `agent.unregister` (all local) | — | A session exists on one machine and in no project, so it is no kind: its records are files in the user's state directory. Landed in `rdm-ext-agents`; see [`agent-sessions.md`](agent-sessions.md). |

The six strain points the brief asked about:

- **Transactions across extensions.** Works. One top-level operation, one
  store, one flush. The spike's external veto rolled back a write the built-in
  extension had staged. What does not fit: side effects outside the store are
  not undone; a `post-write` failure cannot be rolled back; the server needs a
  staging overlay per request (`store/overlay.rs` exists for this); and git
  commit is a separate, later boundary that the changeset journal already
  tracks by path.
- **A veto from one extension on another's kind.** Works mechanically, and is
  the wrong grain per document. See findings 4 and 5.
- **Cross-extension calls.** Work through the host on both transports.
  Re-entry into an extension already on the stack has to be refused. Types are
  lost at the boundary, which will tempt first-party code to link crates
  directly; the rule against that needs to be explicit.
- **Schema evolution.** Documents carry no schema version and should not start
  to. Evolution stays additive with shape-based tolerance, as today (an
  unrecognised anchor type keeps its fields; a retired config key is ignored).
  A kind may declare a pure upcast applied on read. JSON Schema covers shape,
  not rdm's richer rules (transitions, non-null titles), which live in
  `validate` subscribers. Typed deserialisation reports line and column today;
  schema validation over a generic mapping loses that unless the kernel keeps
  a span map.
- **Link grammar versus review targets.** With `Done:` retired, `ItemRef` and
  `ReviewTarget` no longer have a reason to be one type. The kernel gets
  `DocRef { kind, id }` and code references. The review extension owns its
  target type: a `DocRef`, or a change (`head`, `base`), which the kernel sees
  as commit edges exactly as it sees `head`, `base` and `applied_commit`
  today. `change/<sha>` stays the review CLI's spelling and stays unlinkable.
  `src` is a reserved kind name.
- **Search over extension fields.** See the table. The cost of doing it out
  of process is a bulk list: 90 ms for 5000 documents against 46 ms in process.

## Principles that must change

| Principle | Today | Becomes |
|---|---|---|
| [`PRINCIPLE-1`](standards/layering.md#principle-1--core-is-the-source-of-truth) Core is the source of truth | All business logic in `rdm-core` | The kernel holds mechanism. Each domain rule has exactly one owning extension and is reachable only through its operations and events. "One source of truth" survives; "one crate" does not. |
| [`PRINCIPLE-2`](standards/adapters.md#principle-2--interaction-layers-are-thin-adapters) Thin adapters | Adapters call core functions | Adapters are generic views of the operation registry. Still no business logic. |
| [`PRINCIPLE-5`](standards/errors.md#principle-5--matchable-error-enums-in-core) Matchable error enums | Closed enum, exhaustive HTTP mapping | Kernel errors stay a closed enum. Extension errors are namespaced codes with a declared status class; the HTTP mapping for them is by class. |
| [`PRINCIPLE-6`](standards/documents.md#principle-6--documents-are-yaml-frontmatter--markdown-body) Typed frontmatter | `Document<T>` with closed structs | Frontmatter is a preserved mapping validated against registered schemas. Typed structs are views an extension uses internally. Unknown keys survive. |
| [`PRINCIPLE-7`](standards/documents.md#principle-7--status-enums-encode-valid-transitions) Status enums | In core | Owned by the extension that owns the kind. The kernel has no statuses. |
| [`PRINCIPLE-9`](standards/crate-exports.md#principle-9--module-public-api-via-re-exports) Re-exports | `rdm_core::` | The kernel crate's root is the extension API and is versioned as one. |
| [`PRINCIPLE-11`](standards/http.md#principle-11--content-negotiation-at-the-http-boundary) Content negotiation | Per-resource handlers | Generic representations for any kind and operation; first-party routes preserved as a mapping. |
| [`PRINCIPLE-12`](standards/dependencies.md#principle-12--workspace-dependency-management) Feature flags | Optional server | First-party extensions are features of the binary crate. |

"Zero-dependency" in `CLAUDE.md` holds unchanged: built-ins are compiled in,
and executables are opt-in.

## Migration plan

Every step keeps observable behaviour identical, except step 2, which changes
how references are spelled on disk. Each is independently landable and
independently revertible. The operator has committed to the whole sequence
(decision 12).

0. **Delete the retired `Done:` code.** Not a port. It removes the one reason
   `ItemRef` and `ReviewTarget` are tied together. Planned as the
   `retire-done-lines` roadmap.
1. **Preserve unknown frontmatter.** *Done* (phase 1 of the
   `plan-repo-format-foundations` roadmap). Every document's top-level keys
   its type does not declare are kept as the source text of their entries,
   outside serde, in `Document::unknown`, and written back after the declared
   keys (decision 13). The model structs grew no catch-all, so JSON and display
   ignore the extras until step 6. Unknown keys nested inside a declared value
   (a review comment, a run unit) are kept as well, since the
   `extension-ui-and-dag` roadmap: each frontmatter type declares its nested
   mappings and how one is recognised after a change
   (`DeclaredKeys::nested`, `rdm_kernel::frontmatter::Nested`), and the
   kernel puts the undeclared entries back into them.
2. **Write references as `rdm:` links (decision 4).** *Done* (phases 3–4
   of the `plan-repo-format-foundations` roadmap): `phases` and
   `dependencies` are written as links, and `rdm migrate links` respells a
   whole repo's bare roadmap `phases`/`dependencies`, plan
   `implements`/`supersedes` and review `implements` in one changeset,
   touching only those values. A bare entry shared through a YAML anchor
   (anchored, in an anchored list, or an alias) is left as written and
   reported for a hand edit, since respelling it would change its aliases.
   Carved out: the review `target`, still a
   mapping with no string spelling (spike finding 7, "Declared reference
   fields do not cover reviews"); a review comment's `document`, nested in
   the `comments` list that flat top-level declarations do not reach (the
   same finding); and a run record's `roadmap`/`task`/`units[].unit`, whose
   reader has no link-reading path yet (follow-up task
   `run-record-references-as-links`). `phases`,
   `dependencies` and every other reference field are written as full links;
   the reader accepts bare slugs and links. Add `rdm migrate links`. This goes
   before the kernel extraction so the kernel's edge extraction only has to
   treat bare slugs as a read-side compatibility case.
3. **Extract the kernel, inside `rdm-core` first.** Generic `Doc`, the kind
   registry with today's kinds registered statically, `DocRef`, the edge
   table, and tags as a kernel facility. The typed models become views over generic documents. `link.rs`
   stops naming kinds. Then move the module to `rdm-kernel` and re-export from
   `rdm-core`, so no adapter changes.
   *The generic `Doc` has landed* (phase 1 of the `document-kernel` roadmap):
   `rdm_core::doc::Doc` holds a document's top-level frontmatter entries in
   file order, each as its source text, plus its body, and renders a document
   in rdm's on-disk format back byte for byte. `Document<T>` is a typed view:
   `Document::parse` and `Document::from_doc` read it from a `Doc`, and
   `Document::to_doc` and `Document::render` write it into one. Every
   document read and write goes through `Doc`, except `rdm migrate links`'
   in-place respelling and the archive copy, which stay byte splices.
   *The kind registry has landed* (phase 2): `rdm_core::kind` is generic and
   names no kind; `rdm_core::builtin_kinds` registered roadmap, phase,
   task, plan, review and run, until each kind's extension declared it
   (below; `builtin_kinds` is gone), each with an `active` layout and, for
   roadmaps and phases, an `archive` layout. Locating, enumerating and classifying a
   document and resolving a phase number go through the registry, and the
   per-kind path code is gone. A project is not a kind but the scope every
   layout binds as `{project}`. A phase's ID is `{roadmap}/{stem}` with the
   file at `{stem}.md`, and the phase number is a field alias (the
   frontmatter `phase:` read as a `u32`), not a file-name template, because
   any `.md` beside `roadmap.md` is a phase and a number lookup matches the
   frontmatter, not the name. A second alias form, `NumberedPrefix {
   prefix: "phase-" }`, lets a legacy `phase-<n>-<slug>` identifier name a
   bare `<slug>.md` phase (exact stem first, then the remainder, else the
   identifier passes through), and `KindRegistry::holds(kind, layout, path)`
   — the path classifies as that kind in that layout — keeps `roadmap.md`
   from ever resolving as a phase. Reference fields (with relation and relative
   template) and presentation roles are declared but nothing reads them yet:
   phase 3 resolves bare entries through the relative templates and phase 4
   extracts edges by relation. A per-kind `view_check`, the typed parse,
   stands in for a kind's schema so a phase-number lookup still fails on a
   malformed sibling exactly as before.
   *Generic links have landed* (phase 3): `rdm_core::kind::DocRef` is a
   `<kind>/<id>` pair checked against a registry, and the `rdm:` document
   link is `Link::Doc(DocRef)`. `link::parse_in` parses over any
   `KindRegistry`, so every registered kind is linkable as `rdm:<kind>/<id>`
   (reviews and runs included) and a kind registered after startup is
   linkable on that registry; `link::parse` is `parse_in` over the builtin
   registry. The grammar half of `link.rs` names no kind. A registry can
   reserve a name with a note, and the base registry
   (`rdm_core::vocabulary::base_registry()`) reserves `change` that way, so `rdm:change/<sha>` is refused with the registry's note and no
   kind can take the name. Domain code that matches on the four plan-item
   kinds uses `rdm_core::item_ref::ItemRef`, a typed view narrowed from a
   `DocRef` with `ItemRef::from_doc_ref`. `ReviewTarget` is now
   `Item(ItemRef) | Change { head, base }`, stored exactly as before; its
   document half is typed because reviews still target only those four
   kinds, and a review on an arbitrary kind waits for the extension host.
   Resolving a `DocRef` goes through the registry's first layout, except a
   phase, whose numeric stem keeps its lenient lookup. Bare roadmap
   `phases`/`dependencies` entries still read through the typed helpers:
   expanding them through the kinds' relative templates is left to
   phase 4, which turns references into edges.
   *The edge table has landed* (phase 4): `rdm_core::edge` names no kind.
   An `Edge` runs from a `DocRef` to a `Link` (a document, a source path or
   a commit) under a relation, with a `Locator` saying where it is written:
   the markdown body, a declared reference field or other frontmatter value
   (its `FieldPath`, such as `phases[1]` or `comments[0].document`), or the
   body of a *part*. A kind declares parts (`kind::Parts`) as a frontmatter
   list of numbered sub-documents, each with its own markdown body; a
   review's comments are the only builtin parts, so an edge inside a
   comment carries the comment's number. Edges come from three sources:
   body links (`links-to`); declared reference fields, each under its own
   relation, where a bare entry now expands through the field's `relative`
   template (a legacy `phases: [phase-1-a]` entry is a `contains` edge to
   `phase/<roadmap>/phase-1-a`); and any other frontmatter string, at any
   depth, that parses whole as an `rdm:` link (`refers-to`). `EdgeTable`
   reads a project's documents in each kind's primary layout, checked
   through the kind's `view_check`, and answers one filtered read
   (`EdgeFilter` over source kind, target kind, relation and field).
   `rdm backlinks` (item, commit and path targets), rdm-server's backlink
   views and code annotations, and `rdm link list` read it, with unchanged
   output; the backlink result types moved from `link.rs` to `ops::links`,
   so `link.rs` is the grammar only. `rdm link check` and the server's body
   renderer still walk bodies, since they report links that do not parse,
   which are not edges. Not edges yet: a change review's
   `head`/`base`/`applied_commit` (raw SHAs, which reach backlinks and
   `link check` through the review kind's commit-references hook, on top
   of the edge read — see step 7, phase 5), the review `target` mapping,
   and run-record fields (task `run-record-references-as-links`). There is no edge cache; traversal and
   cycle detection belong to the graph extension.
   *The kernel crate has landed* (phase 7): generic documents and the
   frontmatter reader and writer, the kind registry, the `rdm:` link grammar
   over a registry, the edge table, tags, the read-only source port, and the
   store, session and lock machinery now live in the `rdm-kernel` crate,
   which depends on no other rdm crate. `rdm-core` re-exports each module at
   its old `rdm_core::` path (`link` and `frontmatter` as thin shims that add
   the builtin-registry `parse`/`extract_links` and the tests over rdm's own
   types), so no adapter changed; those re-exports were later retired, and
   every crate that names a kernel item now imports it from `rdm_kernel`.
   Kernel errors are a closed enum that
   `rdm_core::Error` converts 1:1; a view check returns a `ViewError`
   carrying its own error, which converts back into the `rdm_core::Error`
   it raised. The fs and git store backends and `rdm-git` implement the
   kernel's traits and stay outside it, but depend only on `rdm-kernel`
   (and each other, and `rdm-git` on `rdm-process`, which depends on no
   rdm crate), not on `rdm-core`: a store names a document in its
   errors through a kind registry the caller attaches (`with_kinds`), the
   git backend reports conflicts as raw paths for `rdm-core` to classify,
   and `rdm-git` answers the kernel's `ChangeSource` and `WorktreeRepo`
   ports while the item resolution and review-source policy built on them
   live in the worktrees extension (`rdm-ext-worktrees`; see step 7). `MemorySourceRepo`'s merge-base and branch
   seeds, which only change reviews read, moved to
   `rdm_core::change::MemoryChangeSource`.
4. **The host and the built-in transport.** Operation registry, event
   dispatch, `pre-write` and `validate`, the operation context map. Wrap existing `ops::*` functions as operations one
   family at a time without moving them. The clap-derive CLI keeps calling
   them directly; the registry runs alongside, held to parity by comparing an
   operation's output with the command's `--format json`.
   *The operation registry has landed* (phase 1 of the `extension-host`
   roadmap): the host is its own crate, `rdm-host`, over `rdm-kernel` alone,
   rather than inside the kernel, so spawning executable extensions later
   breaches no direct-I/O rule and the host still cannot see a domain kind.
   It holds the extension API (`Manifest` with `api` and `requires`,
   `OperationSpec` with JSON Schema input and output in a documented subset,
   a `mutates` flag and adapter hints, the `Extension` and `Host` traits),
   the registry, which registers extensions in dependency order and reports
   each refusal with its reason, and the dispatcher, which runs one
   top-level operation as one changeset, refuses re-entry into an extension
   already on the call stack, and fails the whole call when a nested call
   fails after staging a write. `Host` has the versioned `get`, `delete`,
   `relocate`, the source port and field and tag predicates on `list`
   (`rdm_kernel::query`), plus a path-level store port that `HostStore`
   turns back into a `Store`, so `rdm_core`'s functions run inside an
   operation unmoved. The kernel's queries are the built-in `kernel`
   extension's operations (`doc.list`, `doc.get`, `doc.history`, `edge.list`,
   `doc.tags`).
   The first family wrapped is tasks' JSON commands (`task.list`,
   `task.show`, `task.history`, `task.create`) in the `rdm-ext-tasks`
   crate, compiled into `rdm` behind the default `ext-tasks` feature and
   reached through the hidden `rdm op list|call`; its outputs equal the
   commands' `--format json`.
   *Events and the operation context have landed* (phase 2 of
   `extension-host`): manifests subscribe to `pre-write`, `validate`,
   `post-write` and `post-commit` per kind; refusing subscribers all run,
   in dependency order, and a crash, a missed deadline or an unavailable
   subscriber counts as a refusal; `post-*` failures are reported and undo
   nothing; `rdm commit` delivers `post-commit`. Every call carries a
   context map (the actor and keyed entries) that every operation and
   subscriber reads.
   *Every first-party family is an operation* (phase 3 of
   `extension-host`): one built-in extension crate per family
   (`rdm-ext-{tasks,projects,search,plans,runs,links,roadmaps,reviews}`,
   each a default `ext-*` feature), sharing the non-extension
   `rdm-extkit` glue. Where a command's arm composed more than one core
   call and a JSON constructor, that composition moved into `rdm-core`
   (config resolution, model and verify views, plan/roadmap/phase/review
   views, link-check source decisions, the status-write environment, review
   scoping and restamping, change-review targets, applied-commit lookup), so
   the command and its operation cannot drift. Commands that read the
   invoking checkout or the project's worktrees get them through workspace
   ports on `Host` (two roles, `source` and `checkout`, each with a
   `changes` and a `worktrees` facet, plus recorded facts) that the adapter
   attaches, and the kernel's `VersionedStore::resolve_revision` looks a
   revision up in the plan repo. Parity is held binary against binary by
   `op_parity`: read rows compare JSON, write rows compare what two copies
   staged. Session, git, provisioning, process and code-repo commands stay
   out, each for a stated reason. The contract is
   [`extension-host.md`](extension-host.md).
5. **The executable transport and trust.** JSON-RPC, deadlines, the manifest
   cache, `[extensions]` in config, `rdm ext list|trust|doctor`.
   *The generated CLI has landed* (phase 6 of `extension-host`): a trusted
   executable extension's operations run as `rdm <group> <verb>`, shaped
   from their schemas and adapter hints; see
   [`extension-host.md`](extension-host.md) § "The generated CLI".
6. **UI contribution points, field contributions, and the DAG extension.**
   *Field contributions have landed* (phase 1 of `extension-ui-and-dag`),
   checked on write, shown with the document and named in the edge table.
   *Slots and extension pages have landed* (phase 2): five slots in the
   existing templates, and titled routes under `/x/<extension>/` in the base
   layout and the navigation. *The conformance fixture has landed*
   (phase 3): an executable extension in `rdm-devtools` with every
   contribution type, driven through the real `rdm` and `rdm serve`. The DAG
   extension, the proof, is built separately, outside this roadmap: an
   executable one, against the published protocol.
7. **Move features out, one at a time, least coupled first.** Suggested order:
   runs and cost, agent-config, search, gates, reviews, plans, then tasks and
   roadmaps. Each becomes an `rdm-ext-*` crate behind the trait,
   still compiled in. The generated CLI replaces the derived one family by
   family once its hints reproduce the existing surface.
   *Runs and cost have moved* (phase 1 of `extract-first-party-extensions`):
   run operations, run-file I/O, run refusals, run JSON and rendering, the
   roadmap cost report and the spend commands' human output live in
   `rdm-ext-runs`, and `rdm run`/`rdm cost` call only that crate, so they
   exist only with the `ext-runs` feature. Transcript reading and token
   accounting live in `rdm-transcript`, which depends on no rdm crate. The
   `run` kind's declaration stayed in core until an extension could
   declare a kind (below), and has since moved too.
   *Extensions declare their kinds, and runs does* (phase 5 of
   `extract-roadmaps-and-tasks`): `Extension::kinds` returns the kinds an
   extension owns, and the host registers them on a copy of the registry it
   was built over, after that registry's own kinds and in extension order
   (see [`extension-host.md`](extension-host.md) § Registration). Link
   parsing, the edge table, `link check`, tags, search and stale-write
   naming all read the assembled registry: the CLI's is
   `extensions::kinds()` and the server's `host::kinds()`.
   `rdm-ext-runs` declares the first such kind: its registry entry
   (`kind::RUN_KIND`) and its typed view (`model::{Run, RunUnit, RunRound,
   RunDriver, RunStatus, RunTarget}`) live there, and a build without
   `ext-runs` has no `run` kind at all. Its `rdm describe` entry, which is
   help text, lives there too (`rdm_ext_runs::kind::run_entity`). Every other kind
   followed (phases 7 to 10): core declares no kind, and each of its
   functions reads the registry its caller assembled.
   *Agent-config has moved* (phase 2): the emitter, every template it
   embeds and the raw-skills baseline live in `rdm-ext-agent-config`, and
   `rdm agent-config` is generated from its local `agent-config.emit`, so
   it exists only with the `ext-agent-config` feature. The guide's
   `## Command reference` lists every registered operation beside the
   command that runs it; the CLI resolves that pairing from its host and
   hands it to the operation in the call context. The dispatch agent naming `rdm model resolve` reports
   lives with model policy in `rdm-ext-models` (phase 4); agent-config
   keeps its own `rdm-effort-` prefix for the definitions it ships, and
   renders the model-specific ones it is handed.
   *Search has moved* (phase 3): the search engine and its filters, the
   backlog report built on it, a hit's JSON and its rendering live in
   `rdm-ext-search`, and `rdm search` and `rdm backlog report` call only
   that crate, so they exist only with the `ext-search` feature. `ItemKind`
   stays in `rdm_core::item_ref`, since core's own JSON carries it. Search
   now picks its kinds from a kind registry: every kind whose `searchable`
   role is set, in registration order. Roadmaps, phases, tasks and reviews
   keep typed sources, because their filters (phase and task status, a
   review's comment bodies, roadmaps and reviews skipping a status filter)
   are domain rules the generic query cannot state, and so their results
   are unchanged; any other searchable kind is read through
   `rdm_kernel::query::list` by its title role (else its label), body and
   tags. `--type` and `--status` keep the four kinds' vocabulary, so a
   registered kind is left out under either. The CLI and the
   `search.query` operation search the registry their host assembled, so a
   searchable kind an extension declares is searched with
   no change to search. rdm-server's search endpoint depends on
   `rdm-ext-search` until the server is split (step 8). Searching
   contributed fields is deferred — a contributed field is not searched
   until its contribution says so, and the generic source reads no field
   beyond the title and status roles and `tags`.
   *Model policy has moved* (phase 4): the policy (hosts, dispatch steps,
   profiles, presets, the escalation ladder and the dispatch agent naming),
   the `[models]` config schema and its validation, the model JSON and the
   policy's three refusals live in `rdm-ext-models`. Its `models` extension
   offers `model.resolve` and `model.show` (moved from `projects`, names
   unchanged), `model.agents` and `model.step`; `rdm model` calls only that
   crate, so it exists only with the `ext-models` feature, which `ext-runs`
   and `ext-agent-config` imply. No other extension links the policy:
   `run.round` checks a round's step through `model.step`, and
   `agent-config.emit` asks `model.agents` for the model-specific
   agents and renders them. `Difficulty`,
   `ModelTier` and `Effort` stay in `rdm_core::model`, with
   `Difficulty::model_tier`, the phase estimate's default tier: they are
   the field vocabulary of phases and run rounds, and the default is
   applied inside core's single phase write, so they move with the phase
   and run kinds, not with model policy. Core still carries a config
   file's `[models]` table, as an opaque `toml::Value` it never reads, so
   `rdm config set` and `rdm ext trust` write it back; `toml`'s
   `preserve_order` feature keeps its key order. Two error paths change
   with that: a malformed `[models]` table no longer makes commands that
   do not use model policy warn and ignore the file (it is reported, with
   the same message, by everything that reads the policy), and a rewrite
   keeps a table's unknown keys and key order rather than normalising
   them.
   *Link, history and migrate operations run over the kind registry*
   (phase 5): `rdm link check`, `link list`, `link resolve`, `rdm
   backlinks`, `rdm phase history`/`task history` and `rdm migrate links`
   name no kind. Each kind's own pieces arrive through its registration.
   As data on `KindSpec`: a part's `name` (the key a reference to a part
   spells its number under, and the `#<name>-<n>` label suffix: a review's
   `comment`), the `ref_keys` a reference spells the ID variables under (a
   task's `slug`, a review's `id`), the `commit` role (the field holding the
   source commit a code link without `@rev` resolves at: a phase's and a
   task's `commit`), each reference field's `backlinks` role (`hidden`,
   `waypoint` — a plan's `implements` — or `onward` — a review's
   `implements`, followed one hop from a waypoint) and `link_floor` (a
   roadmap's `phases`/`dependencies`, whose respelling raises
   `min_rdm_version`); two rules are derived from declarations that already
   existed, `KindRegistry::container_of` (a phase is walked under its
   roadmap) and `KindRegistry::ordered` (a kind with a numeric alias is
   walked in alias order). As code, two hooks in the declaration
   (`KindSpec::hooks`): a kind's structural commit references (a change
   review's `head`/`base`/`applied_commit`) and its not-found error (a kind
   without one raises `DocumentNotFound`). Each returns a `ViewError`
   carrying its owner's own error, as a view check does, and like a view
   check they do not cross the wire. A part's code anchor is not a hook:
   its owner computes it (below, reviews). The two pure-kernel pieces moved into the kernel:
   `rdm_kernel::history` walks a document's revisions across its kind's
   layouts (merged by commit time, without reordering the revisions of one
   layout, whenever a non-primary layout has any; a commit that moved the
   document between layouts is listed once; `commits`, which `doc.history`
   lists, holds such a commit fixed and goes by time only between two of
   them), with the typed parse left to the caller; `rdm_kernel::migrate`
   respells a document's declared reference fields in place, which let
   `reference_scalars`, `ReferenceScalar`, `ReferenceStyle` and `Sharing`
   become crate-private, and `Doc::from_view` let `UnknownKeys::entries`
   follow. Link checking, backlinks and resolution now live in
   `rdm_ext_links::ops`, generic over a `&KindRegistry`, with their
   refusals in `rdm_ext_links::Error` (each with the `links.<variant>` code
   and the class it had in core); the four things they need, the project's
   source config, core's error enum, the source selection and the
   comment-target vocabulary, are all shared below the extensions. The
   operations stay in
   the built-in `links` extension rather than rdm-host's `kernel`
   extension (decision D7), since rdm-host may reach only the kernel crate
   and the move would rename their error codes from `links.*` to
   `kernel.*`. The extension's `on`/`reference` input, and the CLI's, are
   still parsed as a review target (`parse_review_target_ref`, decision
   D6), so the accepted forms and every error text are unchanged; that
   parser stays as the shared item-reference grammar, in
   `rdm_core::model`, when reviews move. Byte-for-byte goldens pin every command's
   output (the `link`, `history` and `migrate` families of rdm-cli's
   `cli_snapshots` test).
   Three accepted deviations: run records are now read by `link check` and
   backlinks like every other kind (a run body's link is a backlink, and a
   malformed run file fails both commands); a numeric phase reference
   under a roadmap directory with no `roadmap.md` resolves to the phase
   rather than "not found"; and a roadmap whose `roadmap:` field disagrees
   with its directory is labelled, walked and migrated by its directory,
   its identity everywhere else.
   *Gates have moved* (phase 1 of `extract-review-workflow`): the
   `reviewed` transition gate — its rule, its refusals and the
   `ReviewedGate` a write is evaluated against — lives in `rdm-ext-gates`,
   compiled in by the default `ext-gates` feature. The operator's override
   reaches it as the `gate.override` call-context entry and the context's
   actor (`ReviewedGate::from_context`). `phase.update` and `task.update`
   take the worktree observation once before the write (the probe's answer
   as data, `rdm_core::worktree::WorktreeObservation`, which the worktrees
   extension's `worktree.status` operation returns), call the read-only
   `gate.check` operation with it, and stamp its decision in their single
   write through core's `*_with_gate_override` entries; no extension crate
   links another. A `validate` subscription on `phase` and `task` is the
   fail-closed backstop for any host-run changeset that moves an item into
   `reviewed`: it checks preconditions (a) and (b) without an observation,
   and that a context override is recorded in `gate_override`.
   `rdm phase update`/`rdm task update` and rdm-server's routes reach it
   through `phase.update`/`task.update`; the server maps its errors by their extension error class
   (`refused` to 409), with no gate-specific arm. Whether the gate is
   enabled stays resolved in core, and enabling it implies the requirement
   `gates = "*"`, so a build without the extension refuses the repo. The
   gate reads plans through the plans extension's `plan.list` and review
   records through the reviews extension's `review.records`, on whatever
   host its caller runs it under (phase 6 of `extract-roadmaps-and-tasks`),
   never through the kinds' typed views; a host without those operations
   fails the gate closed. Its approval allowlist (precondition (b): an
   `approve` verdict on a `submitted` or `addressed` change review) is its
   own.
   *Reviews have moved* (phase 2 of `extract-review-workflow`): review
   logic lives in `rdm-ext-reviews`, compiled in by the default
   `ext-reviews` feature — the review operations, comment anchoring,
   comment targets, change reviews (targets, follow-ups, hunks, change
   anchors), the needs-review queue and restamping, their refusals (its
   own error enum, each with the `reviews.<variant>` code and class it had
   in core), and the review JSON and human output. `rdm review …`,
   rdm-server and the `review.*` operations call that crate. The `review`
   kind's declaration and typed view moved there too, in phase 10 of
   `extract-roadmaps-and-tasks`: `rdm_ext_reviews::kind::REVIEW_KIND` with
   its `Parts`, view check and commit-reference hook
   (`model::Review::commit_refs`), `model::Review` and its accessors, and
   `io::{load_review, write_review, list_reviews}`. Core's link parser,
   edge table, `link check`, search and error naming read it through the
   registry the host assembled. What stays in `rdm-core` is the shared
   vocabulary around it: the item-reference grammar
   `model::parse_review_target_ref`, the code-annotation types
   (`kind_links::{CommentTarget, TargetLevel, TargetReason,
   PartAnnotation}`), the source-path grammar
   `paths::normalize_source_path` and the body-line numbering
   `display::body_lines` that `show --numbered` and line anchors share.
   Core's one call into anchor logic, the `annotations` link hook, is gone:
   `ops::links::code_annotations` takes the parts anchored on a code
   location as data. The CLI and the server compute them with
   `rdm_ext_reviews::comment_annotations`, and `link.backlinks` asks the
   new read-only `review.annotations` operation through the host (none,
   when no extension offers it), so no extension crate links another. The
   spike's wildcard field-path reference declarations (finding 7) were not
   built: the kernel's `Parts` already gives a link in a comment's body a
   `Locator::Part` at that comment, `Review::commit_refs` already reports a
   source `applied_commit` on its comment, and the remaining structural
   values inside comments are not link strings. The review code reaches
   roadmaps, phases, tasks and plans only through host operations (plans
   through `plan.list` and `plan.apply-verdict`, below).
   *Plans have moved* (phase 3 of `extract-review-workflow`): plan logic
   lives in `rdm-ext-plans`, compiled in by the default `ext-plans`
   feature — creation with its supersede flip, list filtering, the `plan
   show` assembly (`reviews` and `change_reviews`), update and delete,
   their refusals (its own error enum, each with the `plans.<variant>`
   code and class it had in core), and the plan JSON and human output.
   `rdm plan …` and the `plan.*` operations call that crate; `rdm plan`
   exists only with the feature. The `plan` kind's declaration and typed
   view (`kind::PLAN_KIND`, `model::{Plan, PlanStatus}`, `io::{load_plan,
   load_plan_at, write_plan}`) and two readers of it with no policy,
   `io::list_plans` and `io::PlansByItem` (the latter read only by
   the repository's measurement tooling), moved to `rdm-ext-plans` too. The numeric-phase folding they
   share is the phase rule `item_ref::canonical_item_ref`; the `plans`
   rows of phase and task output stay with those kinds. Review-start
   `--implements` parsing and single-approved-plan inference are in
   `rdm-ext-reviews`; the approval allowlist is private to
   `rdm-ext-gates`. No extension crate depends on another.
   *Plans and reviews through host operations* (phase 6 of
   `extract-roadmaps-and-tasks`): no extension reads a plan or review
   through the other's typed view any more. The plans extension offers
   `plan.list` (by `implements` and status) and the operation-only
   `plan.apply-verdict`, which holds the verdict-derived status rule
   (`rdm_ext_plans::ops::set_plan_status`, superseded is terminal); the
   reviews extension offers the operation-only `review.records`, each
   review as recorded. Review submit applies an `approve` or
   `request-changes` plan review's verdict through `plan.apply-verdict`
   in the review's changeset (a `comment` never reaches the plan), and a
   plan that exists but cannot be read or written fails the submit;
   review start infers `--implements` through `plan.list`; the `reviewed`
   gate reads `plan.list` and one `review.records`; `plan show` reads
   `review.records`; `phase show` and `task show` read `plan.list`; and
   search reads `review.records`. A display read with no extension
   offering its operation shows none, and a submit with no extension
   offering `plan.apply-verdict` lands the review alone, as for a plan
   that no longer exists; the gate and inference fail. rdm-server registers the plans and reviews extensions in a
   second host, `host::reviewing_host`, for the handlers that reach these
   operations, leaving `host()` and the `kinds()` built from it as they
   were. Deferred: running `rdm review` and `rdm phase update` wholly as
   operations rather than handing library functions a store joined to a
   host (`Hosted`), and folding the server's two hosts into one. A
   constraint for phase 7: `phase.update` → `gate.check` → `plan.list`
   must not call back into the roadmaps extension, so if `plan.list` ever
   resolves a phase number through `phase.get` instead of core's
   `canonical_item_ref`, that chain re-enters `roadmaps` and fails
   `Reentrant`; the gate would then have to pass already-canonical
   references.
   *Worktrees have moved* (phase 4 of `extract-review-workflow`): the
   worktree probe and its fail-closed porcelain parser, the worktree-key
   and item-resolution policy, done-ness for `prune`, the review-source pin
   (its base precedence — explicit `--base`, else the item's recorded
   `started_head` when it is an ancestor of HEAD, else the merge-base with
   the default branch — and the source binding), `--start-commit`
   validation, the `rdm worktree` compositions over `rdm-git`, the
   worktree JSON and human output, and `rdm verify run` live in
   `rdm-ext-worktrees`, compiled in by the default `ext-worktrees` feature
   (it needs `git`). Its read-only operations are `review.source` (moved
   from the reviews extension) and `worktree.status`, the worktree side of
   one status write: `phase.update` and `task.update` call it with the
   item, any explicit binding, the item's recorded `started_head` and
   `start_commit`, and whether to observe for the gate, then stamp what it
   returns (`rdm_core::ops::status_write::WorktreeStatus`) through core's
   phase/task half of the write — the invoking-checkout stamp and the
   needs-review warning, which stay in core. `rdm phase update`/`rdm task
   update` run the same sequence (`rdm_extkit::status::prepare_write`),
   calling `worktree.status` as a top-level call of their own, so every
   writer has one path and one refusal when no extension offers it;
   `rdm review source` runs the `review.source` operation. The extension reaches roadmaps, phases and
   tasks only through host operations (`rdm_ext_worktrees::PlanItems`, a
   first instance of the items-through-host-operations pattern): each
   item alone through `phase.get`, `task.get` and `roadmap.get`, which
   read the one document, so a sibling phase or a plan whose file does not
   parse cannot fail a worktree command or widen a review's range, and a
   roadmap's done-ness and progress through `roadmap.show`; only the
   serving extension's `not-found` reads as the item's absence. It reaches
   git only through `rdm-git` for the CLI's compositions and through the
   host's workspace ports in an operation. What stays in `rdm-core` is the observation vocabulary
   (`worktree::{WorktreeCheck, WorktreeObservation}`), which the gates
   extension reads and the worktrees extension produces — neither may
   depend on the other — and `dispatch.verify` resolution (`rdm verify
   resolve`), which is config-key resolution like `gates.reviewed`. A build
   or host without the extension refuses a source binding or a start
   commit, and a `reviewed` write then reaches the gate without an
   observation — the case the server and any call with no checkout
   attached already were — so (c) is skipped there.
   *Tasks have moved* (phase 1 of `extract-roadmaps-and-tasks`): task
   logic lives in `rdm-ext-tasks`, compiled in by the default `ext-tasks`
   feature — creation, update with its transition stamping (completed,
   commit, close reason), promotion and consolidation into a roadmap,
   merge, list filtering (`TaskFilter`, `TaskStatusFilter`, `is_active`),
   their refusals (its own error enum, each with the `tasks.<variant>`
   code and class it had in core), and the task JSON and human output.
   `rdm task …` and `rdm promote` call that crate and exist only with the
   feature; the `task.*` operations call the same functions. The `task`
   kind's declaration and typed view (`rdm_ext_tasks::kind::TASK_KIND`,
   `model::{Task, TaskStatus}`, `TaskStatus::{is_terminal, note}`,
   `io::{load_task, load_task_at, write_task, list_tasks}`,
   `Error::TaskNotFound`) moved to `rdm-ext-tasks` in phase 7 of the same
   roadmap. What stays in `rdm-core` is `model::Priority`, the shared
   `ops::update` vocabulary and `PlanRefJson`, which phase output uses
   too; the tree no longer reads tasks (`tree::build_tree` takes its task
   leaves from the caller). Every other extension reaches tasks only
   through host operations, via one shared helper,
   `rdm_extkit::items::PlanItems` (moved from `rdm-ext-worktrees`, which
   now uses it too): review start and comment targets, a plan
   implementing a task and a run on a task read `task.get`; the
   needs-review queue, search and the backlog report read `task.records`
   (every task with its body and review stamp); the tree reads
   `task.list`; and `rdm review restamp` writes `task.stamp-review`. A
   review anchor's task body is read kind-generically, through the kind
   registry's path. A direct caller (an `rdm` command, an rdm-server
   handler, which now registers the tasks extension) hands those
   functions its store joined to a host (`rdm_extkit::items::Hosted`),
   whose calls never commit or discard the caller's staged writes. In a
   host without the tasks extension, search, the backlog report and the
   tree list no tasks, and every other task read fails with
   `host.unknown-operation`. The tasks extension never calls a `task.*`
   operation through the host. The gate's plan and review reads,
   `--implements` inference and the verdict-derived plan status have
   since moved to host operations (phase 6, above); running `rdm review`
   and `rdm phase update` wholly through a host is still deferred.
   `task.promote` has since moved with roadmaps (below), as
   `roadmap.promote`.
   *Roadmaps and phases have moved* (phase 2 of
   `extract-roadmaps-and-tasks`): roadmap and phase logic lives in
   `rdm-ext-roadmaps`, compiled in by the default `ext-roadmaps` feature —
   creation, update with its transition stamping, estimates and blocked
   reasons, dependencies, delete, split, archive and unarchive, the list
   filters and sort (`RoadmapSort`, `PhaseFilter`, `is_active`), `next`,
   the tree, promote, their refusals (its own error enum, each with the
   `roadmaps.<variant>` code and the class it had in core), and the
   roadmap and phase JSON and human output. `rdm roadmap …`, `rdm phase
   …`, `rdm list`, `rdm next`, `rdm tree` and `rdm promote` call that
   crate and exist only with the feature; the `roadmap.*`, `phase.*` and
   `tree.show` operations call the same functions. The two kinds'
   declaration and typed view (`rdm_ext_roadmaps::kind`, with the phase
   `stem` alias, `model::{Roadmap, Phase, PhaseStatus}` with
   `PhaseStatus::{is_terminal, note}`, the `io` readers and writers
   including `list_roadmaps`, `list_phases`, `resolve_phase_stem` and their
   archived forms, `Error::{RoadmapNotFound, PhaseNotFound}`) moved to
   `rdm-ext-roadmaps` in phase 9 of the same roadmap. What stays in
   `rdm-core` is the kind and layout names with the reserved roadmap slugs
   (`rdm_core::vocabulary::{ROADMAP, PHASE, ACTIVE, ARCHIVE}`), the shared
   `ops::update` vocabulary, the kind-generic status write
   `ops::status_write`, and `PlanRefJson`. Archive and unarchive move documents with the kernel's
   relocate primitive (`rdm_kernel::relocate`), which the host's
   `relocate` shares: it plans every path of a move between layouts and
   stages them as one changeset, refusing before staging anything. A
   numeric phase on an archived roadmap resolves through the kind
   registry's `stem` alias in the archive layout; the CLI has no
   resolution rule of its own. Promote is the roadmaps extension's
   `roadmap.promote`: it reads the task through `task.get` and writes a
   consolidated task through the new `task.fold-into`. Every other
   extension reaches roadmaps and phases only through host operations,
   via `rdm_extkit::items::PlanItems`: review start and comment targets, a
   plan implementing a phase and a run on a roadmap or phase read
   `roadmap.get` and `phase.get`; the needs-review and blocked queues,
   search and the backlog report read the new `roadmap.records` (every
   roadmap with its computed status and its phases); and `rdm review
   restamp` writes the new `phase.stamp-review`. In a host without the
   roadmaps extension, search and the backlog report list no roadmaps or
   phases, and every other roadmap or phase read fails with
   `host.unknown-operation`.
8. **Split the server and the UI.** `rdm-server` becomes the generic HTTP
   adapter; the first-party pages become a web extension.
   *Done* (`split-server-and-ui` phases 1 and 2): the server's routes first
   ran on host operations alone, then left it for `rdm-ext-web`, one
   `web.*` operation each, through the route and asset contributions of host
   API `0.1.8`, which executables have too. `rdm-server` serves `/ops`,
   `/docs`, `/healthz` and what its host's extensions declare, and depends on
   no extension crate, in its tests either. The check of what an HTTP client
   may run moved into the host as a call guard, so it holds for nested calls.

Steps 1 to 6 deliver the DAG extension. Steps 7 and 8 are the larger restructuring.
Every step leaves a working system.

### What the shared crates hold, and why

After step 7, `rdm-core` declares no kind. Each kind's declaration,
document struct and status enum live in the extension that owns it:
`task` in `rdm-ext-tasks`, `plan` in `rdm-ext-plans`, `roadmap` and
`phase` in `rdm-ext-roadmaps`, `review` in `rdm-ext-reviews` and `run` in
`rdm-ext-runs`. Below the extensions, `rdm-core` (over `rdm-kernel`)
holds what more than one of them must agree on. Module by module, with why
each is shared:

- `vocabulary`: the kind, layout and relation names, reserved roadmap
  slugs and phase alias forms every extension and adapter spells alike,
  and `base_registry()`, which every host starts from.
- `model`: the field types more than one kind uses (`Priority`,
  `GateOverride`, `Difficulty`, `ModelTier`, `Effort`, `StatusNote`,
  `ParseError`, `AnchorState`, and `ReviewGuidance`, which the reviews
  extension stores and the guidance extension reads back to judge a
  follow-up by the same text), the review-target grammar (`ReviewTarget`,
  `ReviewTargetKind`, `parse_review_target_ref`, `is_full_commit_sha`,
  `revs_match`) and the scope's `Project` and `Source`.
- `item_ref`: `ItemRef`, `ItemKind`, `item_ref_uri`, `canonical_item_ref`
  and `resolve_phase_stem_in`, the reference grammar that links, plans,
  reviews, gates, worktrees, search and the adapters parse.
- `kind_links`: the vocabulary the links and reviews extensions exchange
  through `review.annotations` (`AnnotationQuery`, `PartAnnotation`,
  `CommentTarget`, `TargetLevel`, `TargetReason`), and the not-found error
  every kind's reader raises (`missing`).
- `document`: `Document<T>` and `DeclaredKeys`, the typed document every
  kind's owner reads and writes.
- `io`: the typed parse at the head and at a revision (`parse_stored`,
  `parse_stored_at`), `rdm.toml` and `project.md` reads and writes, and
  the links file-format floor that both the roadmaps writer and the link
  migration raise (`ensure_links_min_rdm_version`, `links_floor_raise`).
- `error`: the matchable error enum of the shared layer, with the
  refusals that shared code raises. A moved feature's own enum wraps it as
  one transparent `Core` variant
  ([`PRINCIPLE-5`](standards/errors.md#principle-5--matchable-error-enums-in-core)).
  `rdm_extkit` maps it to operation error codes and classes, and the
  server maps it to problem responses.
- `config`: `rdm.toml` and the global config: one file, one key table and
  one validator that the CLI, the server and the gates, models, projects,
  roadmaps and worktrees extensions read. Decision 14 rejected
  per-extension config tables.
- `root`: locating the plan repo and the global config file before any
  host exists (carve-out (a) of
  [`PRINCIPLE-1`](standards/layering.md#principle-1--core-is-the-source-of-truth)).
- `paths`: the scope's paths (`rdm.toml`, the project directory,
  `project.md`) and the source-path normalisation that links and reviews
  share.
- `source_select`: the one source-repository decision that link check
  (`rdm-ext-links`) and change reviews (the CLI's and the server's source
  discovery) both make, with deliberately different fallbacks.
- `worktree`: the worktree observation that the worktrees extension
  produces and the gates extension reads through `gate.check`.
- `json`: the JSON shapes more than one extension emits: `PlanRefJson` and
  `refs` (plans, roadmaps, tasks, extkit), `target_reason_json` and
  `ANCHOR_STATE_NOT_RECORDED` (links, reviews), and the history entry
  (`phase.history`, `task.history`).
- `display`: the label helpers roadmaps and tasks share
  (`gate_override_label`, `plans_label`, `has_tags`, `join_tags`), and
  `body_lines` and `render_numbered_body`, whose numbering review anchors
  and the CLI's numbered bodies must agree on.
- `ops` (`mutate`, `mutate_with`): the one-flush mutation seam that the
  CLI, the server and the extensions route a write through.
- `ops::status_write`: the kind-generic status write (roadmaps, tasks,
  worktrees, extkit).
- `ops::update`: the update request types that roadmaps and tasks both
  apply.
- `ops::history`: a kind's typed revision history, read by
  `phase.history` and `task.history`.
- `ops::id`: the timestamp ids that reviews and runs mint.
- `ops::init` and `ops::project` (`create_project`, `list_projects`):
  creating a plan repo and its first project, which `rdm init` does before
  any host exists and in every build (`rdm-ext-projects` is an optional
  feature), and listing projects, which search, `roadmap.overview` and the
  server span.
- `frontmatter`: test-only (`#[cfg(test)]`), the kernel reader's tests
  over the shared types.
- `test_fixture`: test-only (`#[cfg(test)]`).

`rdm-core` re-exports no kernel module or item.

`rdm-html` is the other library two sides share: `rdm-server`'s generic
pages (`/ops`, `/docs`, the error page) and `rdm-ext-web`'s render markdown,
resolve `rdm:` links, build HAL and extend a base page alike. It is not in
`rdm-extkit`, or every extension would compile a template engine, nor in
`rdm-host`, which names no transport's markup. It knows no kind, and takes
the address of each document's page from the host (`rdm_host::http::Pages`).

Each is shared because extension crates never depend on one another
(outside dev-dependencies), so whatever two of them must agree on lives
below them.

The feature code that used to sit in `rdm-core` now lives with its owner:
link resolution, backlinks, link check, the link migration and the link
JSON in `rdm-ext-links`; project source updates, the `describe` listing and
the project and config JSON in `rdm-ext-projects`; and the tag inventory
and snippet truncation in `rdm-ext-search`. The refusals that only that
code raised left `rdm_core::error::Error` with it, for
`rdm_ext_links::Error` and `rdm_ext_projects::Error`, each keeping the code
and class it had in core
([`PRINCIPLE-5`](standards/errors.md#principle-5--matchable-error-enums-in-core)).

## Risks

- **The kernel grows back.** Every strain above has a "just put it in the
  kernel" answer. The edge table, field predicates on `list`, presentation
  roles, the source port and tags are already five additions to the
  hypothesis. Tags is the one admitted piece of domain vocabulary
  (decision 5); everything else should be admitted only as mechanism.
- **Two APIs in disguise.** If built-ins get typed shortcuts the executable
  path lacks, third parties get a second-class API and the DAG proof proves
  nothing about breaking up first-party code.
- **Behaviour drift during step 7.** 63k lines with dense, specific error
  messages. Parity has to be checked by running both paths, not by review.
- **Concurrency.** The spike's kernel is single-threaded (`RefCell`). The
  server needs per-request staging and either a lock or multiplexed calls per
  extension process.
- **Error quality.** Extension errors are an open set. The actionable,
  matchable errors of
  [`PRINCIPLE-5`](standards/errors.md#principle-5--matchable-error-enums-in-core)
  are a real asset and easy to lose.
- **Gate integrity.** Moving enforcement out of core weakens the property
  `docs/core-enforced-gates.md` exists for unless absence fails closed.
  Decision 7 makes it fail closed for everything.
- **Link migration.** Old binaries during the transition read a repo whose
  `phases` and `dependencies` hold `rdm:` links. Step 2 must land after an
  old binary is able to read both forms, or be gated on a minimum rdm
  version in `rdm.toml`.
- **Cost of the generic CLI.** The current surface has positionals, stdin
  bodies, editor launch, four output formats and top-level verbs. Hints can
  reproduce it, but the hint vocabulary is itself an API.

## Decisions

Made by the operator on 2026-12-09, except decision 13, which the
operator confirmed on 2026-12-10, and decision 14, which came with the
`operation-result-warnings` task on 2026-12-13. **Bold** marks a choice that differs from the
spike's recommendation.

| # | Question | Decision | Consequence |
|---|---|---|---|
| 1 | Bulk edge read in the kernel? | Yes. | One filterable scan of the edge table. Traversal, ordering and cycle detection stay in extensions. |
| 2 | Per-changeset `validate` in place of per-document `pre-write`? | **Both grains.** | `pre-write` stays, limited to single-document checks; see [Events](#events). |
| 3 | How are unknown scalars preserved? | As source text. | Only a registered schema may type an unknown value. |
| 4 | Must reference fields hold full `rdm:` links? | **Yes, everywhere**, `phases` and `dependencies` included. | A file-format migration: migration step 2 and `rdm migrate links`. Bare slugs still read. |
| 5 | Is `tags` an extension or a kernel facility? | **Kernel.** | Tags join the kernel boundary; no tags extension. |
| 6 | How does a gate override reach the gate? | Operation context map. | `--override-gate` sets a context entry the gate extension reads; the gate stages `gate_override` in the same changeset. |
| 7 | What does "required but missing" do? | **Refuse everything.** | Reads fail too; the `rdm ext` commands are exempt. See [Trust](#trust). |
| 8 | Source-repo port: kernel or extension? | Kernel, read-only. | Code links are checkable by the kernel. |
| 9 | Pin trusted executables by hash or path? | Path only. | Upgrades need no re-trust. |
| 10 | Where does generated CLI human output come from? | Both. | Generic table or markdown from the output schema; an extension-supplied rendering wins when present; JSON straight from the output. |
| 11 | Names | `extension`, `operation`, `event`, `slot`, `kind`; `rdm ext`; `rdm-kernel`; `rdm-ext-<name>`. | "Plugin" and "hook" are not used. |
| 12 | How far to go | The whole sequence, steps 1 to 8. | Steps 7 and 8 are planned now, not deferred. |
| 13 | Do unknown frontmatter keys keep their position? | No: they move after the keys a kind declares, keeping their relative order. Confirmed by the operator on 2026-12-10: key order carries no meaning, and anything that depends on it deserves to break. | rdm already rewrites declared keys in its own order, so an absolute position has no fixed neighbour. The first write moves them once; later writes leave them alone. Keeping positions instead would change only the writer's append loop. |
| 14 | How does a problem an operation worked around reach the user, now that core no longer reads the config tables extensions own? | As warnings on the operation's result: `Host::warn` records one, the host returns them once, in order, with a successful top-level call (`CallOutcome::warnings`), and an executable sends its own beside its `op/call` result (protocol `0.1.2`). Rejected: extensions declaring which config tables they own, so core could check them — it would put one extension's schema back in core, and still say nothing of other problems an operation works around. | An extension never writes to stderr; each adapter prints warnings its own way. Warnings from event handlers and failed calls are not reported. |

### Still open

- *Settled:* a `validate` subscriber may not amend the changeset. While an
  event is delivered the host is read-only, so a validator cannot write;
  the gate's override travels through the operation context map
  (`gate.override`), and the gate's own operation stages `gate_override` in
  the same changeset. See [`extension-host.md`](extension-host.md#delivery).
- *Settled:* the server serialises access to an executable extension's
  process with a lock per process, not multiplexed calls (operator,
  2026-12-21). See
  [`extension-host.md`](extension-host.md#executable-extensions-under-a-server).

## Spike findings

### What was built

Worktree `/private/tmp/claude-501/s/677603731353/scratchpad/ext-spike`, branch
`spike/extension-kernel`, directory `spike/`. It is its own cargo workspace and
does not touch the rdm workspace or its lockfile. About 2,000 lines, committed
there as `f13cd963`. It is throwaway code and is not meant to merge.

| Crate | What it is |
|---|---|
| `spike/kernel` (`xk`) | Generic documents on rdm's real `Store`, `Document` and frontmatter code. Kind registry with path templates. Operation registry. Edge table. Changeset validation and events. The stdio transport. A clap command line built at runtime. |
| `spike/rdmx` | Host binary. Two built-in extensions: `base` (kernel queries as operations) and `plan` (roadmap, phase, task, plan, review kinds on today's layout; a few task operations). Benchmarks. |
| `spike/dag-ext` (`rdmx-dag`) | The executable extension. Depends on `serde_json` and nothing from rdm. Contributes the `acme_blocks` reference field to `task`, the operations `graph.show`, `graph.count` and `graph.ping`, a `pre-write` subscription on `task` that refuses cycles, the slot `task.aside`, and the page `graph`. |

To reproduce (the worktree lives in a scratch directory and may not survive a
reboot; the branch holds the code):

```bash
git worktree add <dir> spike/extension-kernel && cd <dir>/spike
PATH=/usr/bin:$PATH cargo build --release
RDMX_EXT=$PWD/target/release/rdmx-dag target/release/rdmx bench
RDMX_ROOT=<a plan repo> RDMX_PROJECT=<project> RDMX_EXT=… target/release/rdmx --help
```

### What worked

- **The protocol, end to end.** The host started the executable, read its
  manifest, generated `rdmx graph show --help` from its schema, ran the
  operation, and served the extension's nested `host/edges` request on the
  same pipe.
- **A field on someone else's kind.** `acme_blocks` on `task` was validated
  by the kernel against the extension's schema (a string where an array was
  required was refused), preserved through an unrelated status update by the
  built-in extension, and turned into `blocks` edges.
- **A veto across extensions, with rollback.** Setting `t3` to block `t1`
  when `t1 → t2 → t3` already held was refused by the external process
  (`[dag-cycle]`), and the write the built-in extension had staged was
  discarded. The file was untouched.
- **A CLI from schemas.** About 80 lines of clap's builder API: nested
  subcommands from operation names, flags and positionals from properties,
  `enum` as possible values, defaults from the environment. It needs clap's
  `string` feature, which the workspace does not enable today.
- **UI fragments.** The task page rendered with the extension's
  "Blocks / Blocked by" panel in `task.aside`, and the extension's own page
  appeared in the navigation.
- **Compatibility.** A repo created by the real `rdm` was read through layout
  templates alone. Generic parse and re-render was byte-identical for 8 of 8
  documents. After the spike wrote to it, the real `rdm` still read it.
- **Lazy start.** With a cached manifest, commands that do not involve the
  extension do not start it.

### Where the hypothesis broke

#### 1. Backlink queries alone are not enough for a graph extension

With only "what links to X" and "what does X link to", the extension walks
from a root two round trips per node. It can never find a component it has no
root for, so "the whole graph" is unreachable, and the walk is 13 times slower
at 5000 nodes (290 ms against 23 ms). **Recommendation:** the kernel exposes
the edge table as one filterable bulk read. Traversal, ordering and cycle
detection stay in the extension; the spike's are about 40 lines.

#### 2. "An extension declares a kind" misses the DAG extension

The DAG extension declares no kind. It needs a field on `task`. Field
contributions had to be added to the model, with collision checks, a prefix
rule, and an answer for what happens when the contributor is absent.

#### 3. Keeping frontmatter "whole" as generic values loses text

Reading unknown keys into a generic value and writing them back, through rdm's
own reader and writer:

| In the file | After one rewrite |
|---|---|
| `other_tool_field: 1.10` | `other_tool_field: 1.1` |
| `sci: 1e3` | `sci: 1000.0` |
| `sha_like: 0123456` | `sha_like: "0123456"` (value kept, style changed) |
| `b: [x, y]` | block list |
| `when: 2026-03-14`, `flag: yes` | unchanged |

`#[serde(flatten)]` into a map does work with `serde-saphyr` and does keep
unknown keys, which makes step 1 small. But it moves them after the typed
keys, and a catch-all of strings fails outright on `1.10` ("expected a
string"). **Recommendation:** the catch-all keeps each unknown scalar's source
text and only a registered schema may type it. `frontmatter.rs` already
reasons about how the reader guesses a bare scalar's type (`GuessedString`,
`quote_scalars_read_differently`), which is the machinery this needs.

#### 4. A per-document `pre-write` is the wrong grain

Three separate reasons:

- An operation that writes two related documents (a phase file and the
  roadmap's `phases` list; promote; archive) is inconsistent between the two
  writes. A validator that runs then sees a state that will never exist.
- An extension cannot receive an event for its own write while it is in the
  middle of the call that made it. The prototype's host has to refuse that
  delivery (`reentrant-event`).
- It costs a round trip per document for nothing.

**Recommendation:** `validate`, once, over the whole changeset.

#### 5. A gate is more than a veto

The `reviewed` gate reads plans and reviews (fine, through the host), but it
also needs the caller's override reason and actor, writes a `gate_override`
block into the very document being validated, and consults a worktree probe
that adapters inject today. "An event that can reject" covers none of those.
The event needs an operation context and access to host ports, and the model
needs a position on whether a validator may amend the changeset.
**Recommendation:** validators may not amend. The gate extension contributes
the `gate_override` field and an operation that stages it, and the status
write and the override travel in one changeset via the context map
(decision 6).

#### 6. The CLI and HTTP are not fully derivable from operation schemas

Generation works for `group verb --flag`. It does not, without hints, give
positionals, bodies from stdin or an editor, top-level verbs such as
`rdm search`, the four output formats, HAL `_links`, or resource-shaped URLs.
The generic output is JSON. **Recommendation:** accept adapter hints in
operation specs, give third-party operations the generic shape, and keep the
existing CLI and routes as a compatibility mapping until hints reproduce them.

#### 7. Declared reference fields do not cover reviews

A review's `target` is a mapping, its commits sit inside a `comments` list,
and its edges originate from a numbered comment. A flat "field → target
template" cannot say that. **Recommendation:** reference declarations take a
path with wildcards, edges carry a locator for where in the document they
start, and the review target gets a string form on write with the mapping
still read.

#### 8. "Long-running" does not describe the CLI

Under the CLI the executable lives for one command. That is cheap for a
native binary and is why the manifest cache matters more than connection
reuse. The long-running case is the server, which the spike did not build.

### Measurements

Release build, Apple M5 Max, in-memory store, single runs. Documents are about
870 bytes each with one body link and one `acme_blocks` reference. Treat these
as orders of magnitude.

| Measurement | Result |
|---|---|
| Start an extension process, `initialize`, shut down | 1.25 ms |
| Built-in operation call | 0.1 µs |
| stdio JSON-RPC round trip | 8.6 µs |

| | N = 100 | N = 1000 | N = 5000 |
|---|---|---|---|
| List tasks in process (scan + parse) | 1.0 ms | 9.2 ms | 46 ms |
| List tasks over stdio, one bulk call | 1.8 ms (87 KiB) | 19 ms (877 KiB) | 90 ms (4.3 MiB) |
| The same, then one `host/get` per document | 4.6 ms | 45 ms | 221 ms |
| Build the edge table in process, cold | 1.0 ms | 10 ms | 50 ms |
| `graph.show`, one bulk edge read, warm table | 0.5 ms | 4.2 ms | 23 ms |
| `graph.show`, per-node backlink queries | 2.2 ms | 25 ms | 290 ms |
| Write N tasks, no external subscriber | 2.5 ms | 26 ms | 132 ms |
| Write N tasks, external validation once per changeset | 3.8 ms | 38 ms | 199 ms |
| Write N tasks, external validation once per document | 5.5 ms | 49 ms | 253 ms |

| CLI invocation (filesystem store, 8-document repo, mean of 200) | Result |
|---|---|
| `rdmx task list`, no executable extension | 3.1 ms |
| `rdmx task list`, extension registered, no manifest cache | 4.4 ms |
| `rdmx task list`, extension registered, cached manifest | 3.2 ms |
| `rdmx graph show`, cached manifest, extension started on demand | 4.8 ms |

Reading them:

- The transport is not the bottleneck. A round trip is under 10 µs; the cost
  is serialising documents. A bulk list over stdio is about twice the
  in-process scan.
- Round-trip count matters once it scales with N. Per-document fetches and
  per-node walks are 2.5 to 13 times slower than their bulk forms.
- External validation costs about 50% on a 5000-document write, nearly all of
  it shipping old and new bodies. That is the case for subscriptions that ask
  for references only.
- There is no index. The edge table is rebuilt per process (50 ms at 5000).
  That is acceptable for the CLI. The server keeps each project's table between
  requests and reads again only the documents whose stamp changed
  ([extension-host.md](extension-host.md#edges-kept-between-calls)).

Those figures are the spike's. The server's own, for the page of a task that 20
others link to, over a git plan repo on disk, every task about 880 bytes with
one body link:

| `GET /projects/<project>/tasks/<task>` | | First request | Median | 90th percentile |
|---|---|---|---|---|
| 5000 tasks, HTML | before | 173 ms | 146 ms | 150 ms |
| | with the edge cache | 187 ms | 17.4 ms | 17.8 ms |
| 5000 tasks, HAL | before | 155 ms | 147 ms | 152 ms |
| | with the edge cache | 169 ms | 17.4 ms | 17.8 ms |
| 1000 tasks, HTML | before | 52 ms | 30 ms | 32 ms |
| | with the edge cache | 54 ms | 5.7 ms | 6.0 ms |
| 1000 tasks, HAL | before | 33 ms | 30 ms | 31 ms |
| | with the edge cache | 35 ms | 5.7 ms | 6.1 ms |

Release builds of the commits before and after the cache, Apple M5 Max (18
cores), APFS, 2026-12-22, one-minute load average 1.9 to 5.1. Each cell is the
median of three runs, the two builds taking turns. A run is one server per
representation and 50 requests, one after another over one connection; the
first is reported apart. To take them again:

```sh
cargo build --release -p rdm-cli
cargo run --release -q -p rdm-devtools --bin rdm-measure -- \
  task-page --rdm-bin target/release/rdm --tasks 5000 --backlinks 20 --requests 50
```

The first request pays for the stamps on top of the build, about 14 ms at 5000
tasks. Later ones still list the project and look at every file's metadata,
so they still grow with it.

### What the spike did not cover

The git store and sessions; the HTTP server and real template slots;
concurrency; deadlines and crash handling beyond "the child exited"; versioned
reads; relocate and delete; error positions for schema failures; an
extension written in an interpreted language; Windows.
