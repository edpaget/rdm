# The extension host

This is the contract a built-in extension is written against today. The
executable transport's protocol (migration step 5 of
[`extension-architecture.md`](extension-architecture.md)) will build on it:
every type below is already serialisable, and the same JSON will cross the
pipe.

The host lives in the `rdm-host` crate. It depends on `rdm-kernel` only, so
it cannot see a domain kind: a built-in extension is written against exactly
the API an executable extension will have.

## Manifest

An extension describes itself with a `Manifest`, read once, at registration:

```json
{
  "name": "tasks",
  "version": "0.25.0",
  "api": "^0.1",
  "requires": { "graph": "^1.2" },
  "operations": [ … ],
  "subscriptions": [
    { "event": "validate", "kinds": ["task"], "detail": "refs" }
  ]
}
```

- **`name`** is lowercase kebab-case: lowercase ASCII letters and digits,
  starting with a letter, words joined by single hyphens (`tasks`,
  `acme-dag`).
- **`version`** is the extension's own semantic version.
- **`api`** is a semver range over the host API version. The host API is
  versioned separately from rdm releases; this host implements
  `rdm_host::API_VERSION`, `0.1.0`.
- **`requires`** names other extensions and the version range of each.
- **`subscriptions`** names the write-path events the extension handles,
  each for the documents of some kinds; see [Events](#events).

## Registration

`ExtensionHost::builder(&kinds).extension(…).build()` reads every manifest
and registers the extensions in dependency order, ties broken by name. The
built-in `kernel` extension is always registered first.

An extension is **refused**, and not registered, when any of these holds;
`ExtensionHost::refusals()` reports each with its reason, and none of its
operations is callable (calling one is an unknown operation):

| Reason | When |
|---|---|
| `ApiUnsupported` | its `api` range does not match the host API version |
| `MissingRequirement` | a required extension is not present |
| `RequirementVersion` | a required extension's version is outside the range |
| `RequirementRefused` | a required extension was itself refused (transitively) |
| `Cycle` | its requirements form a cycle; every member is refused |
| `DuplicateExtension` | an extension of the same name was given first, whether or not that one registered |
| `OperationConflict` | one of its operation names is already registered |
| `InvalidManifest` | a bad extension or operation name, a repeated operation, a hint naming no input property, a subscription naming no kind (`EmptySubscription`), or two subscriptions to one event (`DuplicateSubscription`) |
| `InvalidSchema` | an input or output schema outside the supported subset |
| `ManifestFailed` | the extension failed to produce a manifest |
| `UnknownKind` | a subscription names a kind the host does not register |

## Operations

```json
{
  "name": "task.show",
  "summary": "Show a task, with the plans implementing it",
  "input":  { "type": "object", "required": ["project", "slug"], … },
  "output": { "type": "object", "required": ["kind", "slug", …], … },
  "mutates": false,
  "hints": { "positional": ["slug"], "env": { "project": "RDM_PROJECT" } }
}
```

- **`name`** is `<group>.<verb>`, both kebab-case. The group is the command
  group an adapter will render it under.
- **`input`** and **`output`** are JSON Schemas in the subset below. The host
  validates the input before the extension runs — invalid input never
  reaches it — and the output after it returns.
- **`mutates`** says whether the operation may stage writes. A read-only
  operation that stages one fails.
- **`hints`** are advisory, for adapters: `positional` properties, in
  order; `env`, a property's default taken from an environment variable;
  `body`, the property that is the document body. Each must name a
  top-level property of the input schema. Nothing consumes them yet.

### The JSON Schema subset

The host enforces exactly this subset and refuses any other keyword at
registration, so no constraint is ever silently left unenforced.

- `type`: a name or an array of names, from `object`, `array`, `string`,
  `integer`, `number`, `boolean`, `null`;
- `properties`, `required`, `additionalProperties` (a boolean or a schema);
- `items` (one schema for every element);
- `enum`, `const`;
- `minLength`, `minItems`, `minimum`, `maximum`.

`title`, `description`, `default`, `examples`, `$comment` and `$schema` are
accepted and ignored. A violation names where it is as a JSON pointer:
`/tags/0: expected string, found number`.

## The `Host` an extension sees

An extension's `call(op, input, host)` reaches everything through
`&mut dyn Host`:

- **Documents.** `kinds()`; `list(&DocQuery)` with kind, tag (AND) and
  field-equality predicates; `get(project, doc, at)`, as it is now or at a
  revision; `put`, `delete`, and `relocate(project, doc, layout)` (read where
  it is, written at the target layout, deleted at the old path). A document
  is located across its kind's layouts in declaration order, so an archived
  one is found where it is.
- **Edges.** `edges(project, &EdgeQuery)`: the kernel's `EdgeFilter`, plus
  optionally only those from or to one document.
- **Tags.** `tag_counts(project, kinds)`.
- **Source port.** `source_rev_parse`, `source_read`, `source_diff`; they fail
  with `NoSourceRepo` when the caller attached no source repository.
- **Store port.** `read_path`, `path_exists`, `list_dir`, `write_path`,
  `delete_path`, `head`, `read_path_at`, `path_revisions`. `HostStore` turns
  these back into a `Store + VersionedStore`, so code written against the
  store traits (all of `rdm_core`) runs inside an operation unmoved, and a
  built-in extension gets no typed shortcut an executable one would lack.
  Its `commit` and `discard` do nothing: the host owns them.
- **Calls.** `call(op, input)` calls another operation through the host.
- **Context.** `context()`: the call's [context](#the-call-context).

An extension fails with an `ExtensionError`: a code namespaced by the
extension (`tasks.task-not-found`), an actionable message, and a status
class (`invalid-input`, `not-found`, `conflict`, `refused`, `internal`). A
host error converts into one with `?`, as `host.<variant>`
(`host.reentrant`); a nested operation's own failure keeps its code.

## One top-level operation is one changeset

`ExtensionHost::call(Ports { store, source, context }, op, input)` is the
top-level call. It returns a `CallOutcome`: the operation's `output`, and
`reports`, the `post-write` subscribers that failed.

- Every write any extension makes while it runs, nested calls included, is
  staged in the one store, each document write after its `pre-write`
  delivery.
- On success of a mutating operation, its changed documents are delivered
  once as `validate`; then the store is committed — flushed into the
  session's changeset — exactly once; then they are delivered as
  `post-write`. A read-only operation is never committed and raises no
  `validate` or `post-write`.
- On any failure (the extension's, invalid output, a read-only operation
  that wrote, a poisoned call, a `pre-write` or `validate` refusal)
  everything is discarded and nothing reaches disk. A `pre-write` refusal
  wins over every other outcome.
- **Nested failures poison.** The store has no savepoints, so a nested call
  that fails after its subtree staged a write fails the whole top-level call
  with `NestedCallFailed`, even if the caller handled the error. A nested
  call refused before it runs — unknown operation, invalid input, re-entry,
  an unavailable extension — stages nothing and does not poison, so an
  extension can probe for an optional operation.
- **Precondition:** nothing is staged in the store when the call begins.
  The CLI stages nothing before running a command.

## Events

An extension subscribes, in its manifest, to write-path events for the
documents of some kinds, and handles them in `Extension::event(event,
host)`, answering a `Verdict`: `Accept` or `Refuse(reasons)`. Only
document writes raise events: a path that is no registered kind's document
is staged without any.

| Event | When | Can refuse |
|---|---|---|
| `pre-write` | each document write, before it is staged | yes |
| `validate` | once per successful mutating top-level operation, over its whole changeset, before the flush | yes |
| `post-write` | once per top-level operation, after the flush | no |
| `post-commit` | after a commit lands (`rdm commit`) | no |

```json
{ "event": "validate", "kinds": ["task", "phase"], "detail": "refs" }
```

An extension has at most one subscription per event, and each names at
least one kind; a subscription to a kind the host does not register refuses
the extension at registration.

### The payload

Each subscriber is sent an `Event`: `event`; `operation`, the top-level
operation (absent for `post-commit`); `context`; `changes`, only those of
the kinds it subscribed to, in path order; and `commit`, the commit's ID,
for `post-commit` only. A subscriber with no matching change is not woken.

Each `Change` names the document — `kind`, `id`, `project`, `layout`,
`path` — and, except for `post-commit`, a `delta`: `action` (`created`,
`modified`, `deleted`), `changed_fields` (the top-level keys whose source
text differs, or that were added or removed; a side that does not exist or
does not parse has none), `body_changed`, and under `"detail": "full"` the
source text `old` and `new`. Under `"detail": "refs"`, the default, `old`
and `new` are left out. `post-commit` changes carry no `delta`: a commit
spans many operations, so they are references to the committed documents
only.

### Delivery

- Subscribers run in registration order — dependency order, ties by name —
  and **every** subscriber runs: the caller of a refused operation gets
  every refusal (`Error::Refused { op, event, failures }`), not the first.
- **`pre-write` sees one document.** It is delivered as the document is
  about to be staged, with `old` what the store holds now and `new` what is
  being written (absent for a delete). It cannot see the rest of the
  operation's writes, which may be half done, so it is **unsuitable for
  cross-document rules**: use `validate` for those.
- **`pre-write` is not delivered to an extension on the call stack**: not
  for its own writes, nor for writes made on its behalf by operations it
  called. `validate` and `post-write` run after the operation returns, so
  they are delivered to the writing extension too.
- **A `pre-write` refusal is sticky.** The refused write is not staged and
  the writer gets an error (`WriteRefused`, or the kernel's `WriteRefused`
  through the store port); every later write of the call fails at once,
  unasked; and the top-level call fails with `Refused`, even if the writer
  swallowed the error.
- **Events read and never write.** While an event is delivered, the
  subscriber's `Host` is read-only: `put`, `delete` and `relocate` fail
  with `WriteInEvent`, the store port's writes with the kernel's
  `WriteRefused`, and calling a mutating operation is refused before it
  runs. Read-only operations may be called. In particular **a `validate`
  subscriber may not amend the changeset**: a rule that needs to record
  something stages it in its own operation, and an input such as a gate
  override reaches it through the [call context](#the-call-context).
- **`post-write` and `post-commit` cannot refuse.** A failure there —
  an error, a crash, a missed deadline, even a `Refuse` — is reported and
  undoes nothing: `CallOutcome::reports` for `post-write`, the return value
  of `ExtensionHost::committed` for `post-commit`. `rdm op call` and
  `rdm commit` print each as `warning: …` on stderr.
- **`post-commit` fires after the git commit**, not after the flush:
  `rdm commit` calls `ExtensionHost::committed(ports, &CommitInfo { id,
  paths })` once its commit lands, in all three modes, and only when a
  commit was made. rdm-server's commit route does not deliver it yet; it
  will when the server adopts the host.

### How a subscriber fails

The host classifies every failure once, so each means the same for every
transport. For `pre-write` and `validate`, each is a refusal:

| `SubscriberFailure` | When |
|---|---|
| `Refused { reasons }` | it answered `Refuse` |
| `Failed(error)` | it returned an `ExtensionError` |
| `Crashed { message }` | it panicked |
| `DeadlineExceeded { deadline_ms, elapsed_ms }` | it answered after the deadline; the answer is discarded |
| `Unavailable { reason }` | it crashed earlier |

- **Crash.** A built-in's `event` runs under a panic guard; a panic is
  `Crashed` with the panic's text. The extension's state can no longer be
  trusted, so it is unavailable for the rest of the host's life — and so is
  any extension a nested call left mid-call during the unwind. A later
  event that should reach it fails as `Unavailable` (fail closed), and
  calling one of its operations fails with `ExtensionUnavailable` before
  anything runs.
- **Deadline.** Every delivery is timed. The deadline is
  `DEFAULT_EVENT_DEADLINE` (10 s), or what
  `ExtensionHostBuilder::event_deadline` sets. A built-in runs on the
  caller's thread and cannot be preempted, so its deadline is applied to
  its answer when it arrives; the executable transport will also kill a
  late child.
- **No handler.** The default `Extension::event` fails with
  `host.event-not-handled`, so an extension that subscribes without
  implementing it refuses rather than accepting unseen.

## The call context

Every top-level call carries a `CallContext`, passed in `Ports`: the
`actor`, when the adapter knows who is calling, and keyed entries. Every
operation reads it through `Host::context()` and every subscriber through
`Event::context` as well; nothing in the call can change it.

A key is `<namespace>.<name>`, both lowercase kebab-case, the namespace
naming who reads it; any other key is refused with
`ContextError::InvalidKey`. Values are JSON. By convention, when
`task update` and `phase update` become operations, `--override-gate
<reason>` becomes the string entry `gate.override`, which the gate
extension reads.

## Re-entry is refused

An extension calls another only through `host.call`. A call into an
extension already on the call stack — itself, or one further out — is
refused with `Reentrant { op, extension, stack }` before anything runs.
Calling another extension, or the same one again after it returned, is
allowed.

## The kernel's operations

The built-in `kernel` extension offers the kernel's own queries, all
read-only, written only against `Host`:

| Operation | Input | Output |
|---|---|---|
| `doc.list` | `{project, kinds?, tags?, where?: [{field, equals}]}` | `[{kind, id, path, tags, entries: [{key, text}], body}]` |
| `doc.get` | `{project, kind, id, at?}` | that document object, or `null` |
| `edge.list` | `{project, source_kind?, target_kind?, rel?, field?, from?, to?}` | `[{source, target, rel, locator}]` |
| `doc.tags` | `{project, kinds?}` | `[{tag, count, kinds: {kind: n}}]` |

Entries stay source text. `where` compares a top-level field's value when it
is a single YAML scalar, quoting removed. `from`/`to` and `source` are
`<kind>/<id>`; `target` is the `rdm:` link. `locator` says where the link is
written: `{in: "body", start, end}`, `{in: "part", part, start, end}` or
`{in: "field", path, part?}`.

## Built-in extensions

A built-in extension is a crate implementing `rdm_host::Extension`, named
`rdm-ext-<name>`, depending on `rdm-host` and `rdm-core`. **Extension crates
never depend on each other**: one that wants another's behaviour calls its
operations through `host.call`, or publishes a thin client over it, so the
built-in path grows no coupling the executable path cannot have.

It is compiled into `rdm` as a cargo feature of `rdm-cli`, on by default:

```toml
[dependencies]
rdm-ext-tasks = { path = "../rdm-ext-tasks", optional = true }

[features]
default = ["server", "git", "ext-tasks"]
ext-tasks = ["dep:rdm-ext-tasks"]
```

and registered in `rdm-cli/src/extensions.rs` under `#[cfg(feature = …)]`.
`rdm-ext-tasks` offers `task.list`, `task.show`, `task.history` and
`task.create`, wrapping the existing `rdm_core` functions; each operation's
output equals the matching `rdm task … --format json`.

## The `rdm op` entry point

`rdm op list` lists the registered operations (`--format json`: every spec
with its extension, plus `refused`); `rdm op call <name> --input '<json>'`
runs one as a top-level call over the plan repo's store and prints its
output. Its call context's actor is the review author (`RDM_REVIEW_AUTHOR`,
else the OS user), and each `--context <key>=<value>` (repeatable) adds an
entry, the value read as JSON when it parses and as a string otherwise; a
malformed entry or key exits 1 naming it. Both are hidden from `rdm --help`: the visible generated command
surface is decided later. `op` is a reserved command-group name.
