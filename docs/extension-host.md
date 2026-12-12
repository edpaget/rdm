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
  "operations": [ … ]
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
| `InvalidManifest` | a bad extension or operation name, a repeated operation, or a hint naming no input property |
| `InvalidSchema` | an input or output schema outside the supported subset |
| `ManifestFailed` | the extension failed to produce a manifest |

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

An extension fails with an `ExtensionError`: a code namespaced by the
extension (`tasks.task-not-found`), an actionable message, and a status
class (`invalid-input`, `not-found`, `conflict`, `refused`, `internal`). A
host error converts into one with `?`, as `host.<variant>`
(`host.reentrant`); a nested operation's own failure keeps its code.

## One top-level operation is one changeset

`ExtensionHost::call(Ports { store, source }, op, input)` is the top-level
call.

- Every write any extension makes while it runs, nested calls included, is
  staged in the one store.
- On success the store is committed — flushed into the session's changeset
  — exactly once, and only for a mutating operation.
- On any failure (the extension's, invalid output, a read-only operation
  that wrote, a poisoned call) everything is discarded and nothing reaches
  disk.
- **Nested failures poison.** The store has no savepoints, so a nested call
  that fails after its subtree staged a write fails the whole top-level call
  with `NestedCallFailed`, even if the caller handled the error. A nested
  call refused before it runs — unknown operation, invalid input, re-entry —
  stages nothing and does not poison, so an extension can probe for an
  optional operation.
- **Precondition:** nothing is staged in the store when the call begins.
  The CLI stages nothing before running a command.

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
| `tag.list` | `{project, kinds?}` | `[{tag, count, kinds: {kind: n}}]` |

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
output. Both are hidden from `rdm --help`: the visible generated command
surface is decided later. `op` is a reserved command-group name.
