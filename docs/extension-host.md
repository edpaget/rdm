# The extension host

This is the contract an extension is written against. A built-in extension
implements it in Rust, compiled into `rdm`; an executable extension is a
separate program speaking the same API over a pipe — see
[Executable extensions](#executable-extensions), and
[`extension-protocol.md`](extension-protocol.md) for the protocol. Every
type below is serialisable, and that JSON is what crosses the pipe.

The host lives in the `rdm-host` crate. It depends on `rdm-kernel` only, so
it cannot see a domain kind: a built-in extension is written against exactly
the API an executable extension has.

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
  ],
  "routes": [
    { "method": "GET", "path": "/projects/{project}/tasks", "op": "tasks.page" }
  ],
  "assets": [
    { "path": "/app.js", "media_type": "text/javascript", "text": "…" }
  ],
  "slots": [
    { "slot": "roadmap.header", "op": "tasks.roadmap-header" }
  ],
  "fields": [
    { "kind": "phase", "field": "tasks_effort", "schema": { "type": "integer" } }
  ]
}
```

- **`name`** is lowercase kebab-case: lowercase ASCII letters and digits,
  starting with a letter, words joined by single hyphens (`tasks`,
  `acme-dag`).
- **`version`** is the extension's own semantic version.
- **`api`** is a semver range over the host API version. The host API is
  versioned separately from rdm releases; this host implements
  `rdm_host::API_VERSION`, `0.1.15` (`0.1.1` added an operation's
  `renders`, `0.1.2` the `warnings` an executable's `op/call` response may
  carry, `0.1.3` the link declarations of each wire kind — a part's
  `name`, the `ref_keys` and `commit` roles, a reference field's
  `backlinks` and `link_floor` — each optional with the old behaviour as
  its default, `0.1.4` the `numbered-prefix` alias form the phase kind's
  legacy stems are declared in, `0.1.5` links to one part of a document —
  a kind's part `fragment` and an edge's `part` target, `0.1.6` a kind's
  declared status values and their lifecycle stages, `0.1.7` the adapter
  hints that state a whole command interface — `body_input`, `project`,
  `flags` (a flag's `short` among them), `conflicts`, `requires`, `required_unless`, `adapter_flags` and
  `command` — and a view hint's `label`, `0.1.8` a manifest's `routes` and
  `assets`, `0.1.9` `repo_list`, which lists a source repository's files at a
  revision, `0.1.10` a manifest's `fields` and each registry kind's
  `contributed`, `0.1.11` a manifest's `slots` and a route's `title`,
  `0.1.12` `last_changes`, the last commit of each of several documents,
  `0.1.13` the error class `upstream`, `0.1.14` the `heading` of an edge's
  `code` target, `0.1.15` the `id` of each entry `repo_list` lists,
  `repo_read_object` and `repo_reachable`;
  `^0.1` still matches it). A child that decodes the registry against the `0.1.3`
  schema fails on that alias form, one that decodes edges against the
  `0.1.4` schema on a `part` target, and one that decodes them against the
  `0.1.13` schema on a `code` target's `heading`, so an extension that reads
  edges should require `^0.1.14`; see
  [the protocol's Version](extension-protocol.md#version).
- **`requires`** names other extensions and the version range of each.
- **`subscriptions`** names the write-path events the extension handles,
  each for the documents of some kinds; see [Events](#events).
- **`routes`** and **`assets`** name the HTTP routes the extension's
  operations answer and the static files it serves; see
  [HTTP routes and assets](#http-routes-and-assets).
- **`slots`** names the places in the server's own pages the extension
  fills, each with one of its operations ([Slots](#slots)). There are five:
  `task.aside`, `phase.aside`, `roadmap.header`, `nav` and `search.result`.
  An extension fills a slot at most once, with an operation that is read-only
  and not `local`. One that declares any should require `^0.1.11`.
- **`fields`** names the frontmatter fields the extension adds to kinds it
  does not own; see [Contributed fields](#contributed-fields).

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
| `OperationConflict` | one of its operation names is declared by an extension given before it, whether or not that one registered — an operation name belongs to the first extension given that declares it, decided before requirements are resolved |
| `InvalidManifest` | a bad extension or operation name, a repeated operation, a hint naming no input property, a subscription naming no kind (`EmptySubscription`), two subscriptions to one event (`DuplicateSubscription`), a route or an asset that cannot be declared (`InvalidRoute`, `InvalidAsset`; see [HTTP routes and assets](#http-routes-and-assets)), a slot that cannot be filled as declared (`InvalidSlot`), or a contributed field that is badly named or repeated (`InvalidField`, `DuplicateField`) |
| `InvalidSchema` | an input or output schema outside the supported subset |
| `ManifestFailed` | the extension failed to produce a manifest |
| `NameMismatch` | it was given a name (`named_extension`) and its manifest gives another |
| `InvalidKind` | a kind it declares cannot be registered: its declaration is malformed, its name is reserved (`src`, or a name the host's base kinds reserve), or the kind is already registered or declared by an extension given before it. The reason names the kind, and none of the extension's kinds is registered |
| `RouteConflict` | the host is built for an HTTP server, and one of the extension's routes or assets could answer a path the server keeps for itself, or one an extension given before it answers; see [Mounting](#mounting) |
| `UnknownKind` | a subscription names a kind the host does not register: neither one of its base kinds nor one a registered extension declares |
| `FieldConflict` | a field it contributes is the kind's own, or is declared for that kind by an extension given before it, whether or not that one registered |
| `UnknownFieldKind` | it contributes a field to a kind the host does not register |
| `InvalidFieldSchema` | the schema of a field it contributes is outside the supported subset |

A refusal names the extension by its manifest's name, or by its position
(`#<n>`, the `kernel` extension being `#0`) when its manifest could not be
read.

**Kinds.** A built-in extension declares the kinds of document it owns by
implementing `Extension::kinds`, which returns a `KindSpec` for each — its
layouts, references, view check and link hooks — and none by default. Every
kind rdm ships is declared this way: the registry a builder is given in rdm,
`rdm_core::vocabulary::base_registry()`, declares none and reserves
`change`, so a build without an extension does not know its kinds, and the
registry's kind order is the order the extensions are given. The
host registers them after the kinds the builder was given, and
`ExtensionHost::kinds()` is the whole registry: link checking, backlinks, tag
counts and `doc.list` read a declared kind exactly as they read a base one.
`into_kinds()` takes the registry out of the host, for an adapter that needs
it without the extensions.

- A kind, like an operation name, belongs to the first extension given that
  declares it, decided before requirements are resolved and whether or not
  that extension registers. The kinds are listed in the order their
  extensions are given, whatever order those register in.
- An extension that is refused contributes no kind.
- A subscription may name a kind any registered extension declares, given
  earlier or later, without requiring that extension.
- An executable extension cannot declare a kind: the manifest has no field
  for one, and a kind's checks and hooks are functions. It can add
  [fields](#contributed-fields) to the kinds others declare.

What the kinds share lives below the extensions, because extension crates
never depend on one another: `rdm-kernel` holds the registry mechanism
(`KindSpec`, `KindRegistry`), and `rdm-core` the registry's base, the names
the kinds and the reference grammar spell alike (`rdm_core::vocabulary`),
the reference grammar itself (`ItemRef`, `ReviewTarget`) and the field types
more than one kind uses (`Priority`, `GateOverride`, `Difficulty`,
`ModelTier`, …). `rdm-host` sees no domain kind, and `rdm-extkit` is glue,
not a kind's home. See
[What the shared crates hold, and why](extension-architecture.md#what-the-shared-crates-hold-and-why).

### Contributed fields

An extension may add top-level frontmatter fields to a kind it does not own,
built in or executable alike. Each entry of the manifest's `fields` is one
field of one kind:

```json
{ "kind": "task", "field": "acme_blocks",
  "schema": { "type": "array", "items": { "type": "string" } },
  "reference": { "rel": "blocks" } }
```

- **`kind`** is one registered kind, declared by an extension given earlier or
  later. There is no wildcard: a field wanted on several kinds is listed once
  for each. `project.md` is no document of a kind, so it takes none.
- **`field`** is lowercase snake_case and begins with the first word of the
  extension's name and an underscore: `acme-dag` may contribute
  `acme_blocks` or `acme_dag_blocks`. One the kind uses itself is refused (a
  key it declares, its title, status or commit field, an alias or reference
  field, its parts' list, `tags`). A field of a kind belongs to the first
  extension given that declares it, as an operation name does.
- **`schema`** is a JSON Schema in the [subset](#the-json-schema-subset). The
  field itself is never required.
- **`reference`** marks a field that holds links. Every string in its value
  is then a whole `rdm:` link, and the link's edge carries `rel` in place of
  `refers-to`. `rel` is lowercase kebab-case and neither `links-to` nor
  `refers-to`; another relation's name may be reused. There is no template
  for a bare value, as a kind's own reference field has.

**A value is checked when a write changes it.** Before the host stages a
document of a kind with contributed fields, through any of its methods and by
whichever extension, it compares each such field's text with what the
document held. A field that is new or whose text differs is read as JSON and
validated, and an invalid value refuses the write:

- a quoted scalar is a string; a plain one is a boolean or a number only
  where the schema admits one, so `1.10` under `"type": "string"` is
  `"1.10"`; an empty value is `null`. The file's own text is never respelled;
- in a reference field, a string that is not a whole `rdm:` link (a bare
  `t2`) is a violation;
- a field written twice is one too.

`put` and `relocate` fail with `Error::InvalidField { doc, field, extension,
violations }`, code `host.invalid-field`, class `invalid-input` (400 over
HTTP); the store port fails with the kernel's `WriteRefused`, its reason
naming the same. Nothing is staged, and the call is not poisoned: the
operation may write a corrected value.

An invalid value already in the file — edited by hand, or written before the
extension was installed or upgraded — therefore never blocks a write that
leaves it alone, and removing a field is always allowed. That holds for a
document moved to another layout (archived), and for one moved to another ID
by removing it and then writing it anew in the same call, as `roadmap.split`
moves a phase. `phase` and `task` are different kinds: a task promoted to a
phase takes its fields along, and one contributed to `phase` too is checked
there as new, so an invalid value refuses the promotion until it is corrected
or removed.

**Shown with the document.** `doc.get` and `doc.list` return the contributed
fields a document has under `contributed`, omitted when there is none, and
`task.show`, `task.create`, `task.update`, `task.merge`, `roadmap.show`,
`phase.show`, `plan.show`, `review.show` and `run.show` do too; the views of
the `show` operations give each a row naming its extension. An invalid value
is shown with its `problems`. With `at`, `doc.get` reads the values of that
revision, and the others the current ones, as their other metadata is. An
extension adds them to its own output, a JSON object, with `rdm_extkit`'s
`Kit::with_contributed`, or through `Host::contributed`. An undeclared key is
not shown.

The links in a contributed field are backlinks of what they name (`rdm
backlinks`), as the links under an undeclared key are.

The registry lists the fields of each kind (`Kind::contributed`). An
extension that declares any should require host API `^0.1.10`. When the
extension is gone the fields stay in the documents, and their links are still
edges, under `refers-to`.

**A worked example.** `acme-dag` records which tasks a task blocks. Its
manifest declares the field and an operation that sets it:

```json
{ "name": "acme-dag", "version": "1.0.0", "api": "^0.1.10",
  "operations": [
    { "name": "acme-dag.block", "summary": "Record what a task blocks",
      "input": { "type": "object", "required": ["project", "slug", "blocks"],
        "properties": { "project": { "type": "string" }, "slug": { "type": "string" },
          "blocks": { "type": "array", "items": { "type": "string" } } } },
      "output": { "type": "object" }, "mutates": true }
  ],
  "fields": [
    { "kind": "task", "field": "acme_blocks",
      "schema": { "type": "array", "items": { "type": "string" } },
      "reference": { "rel": "blocks" } }
  ] }
```

In Rust the operation reads the task, sets the field and puts it back; every
other line of the file keeps its text:

```rust,ignore
let task = DocRef::new("task", slug);
let mut doc = host.get(&project, &task, None)?.ok_or_else(|| no_such_task(slug))?;
doc.set_field("acme_blocks", &blocks)?; // ["rdm:task/t2", "rdm:task/t3"]
host.put(&project, &task, &doc)?;       // refused if one is not an `rdm:` link
```

The field is then part of the task wherever it is read:

```console
$ rdm op call acme-dag.block --input '{"project":"p","slug":"t1","blocks":["rdm:task/t2"]}'
$ rdm task show t1
…
acme_blocks (acme-dag): rdm:task/t2
$ rdm op call edge.list --input '{"project":"p","rel":"blocks"}'
[{"source":"task/t1","target":"rdm:task/t2","rel":"blocks",…}]
$ rdm backlinks task/t2
```

**A named extension.** `ExtensionHostBuilder::named_extension(name, extension)`
adds an extension under the name its configuration gives it — an executable
extension is named by the name it is trusted as — and holds it to
that name, whatever the transport:

- when an extension of that name was given before it — a built-in, say — it
  is refused as `DuplicateExtension` without its manifest being read, so an
  executable is not even started, and the earlier one stays registered;
- when its manifest cannot be read, it is refused under its name
  (`ManifestFailed`), not by position;
- when its manifest gives another name, it is refused as `NameMismatch
  { expected, found }`.

Refused either of the last two ways, the name counts as given and refused:
an extension requiring it is refused as `RequirementRefused`, and a later
extension of the name as `DuplicateExtension`.

**Requirements.** `ExtensionHost::unmet_requirements(&required)` checks a set
of required extensions — a name and a semantic version range each — against
the built host, and returns each one it does not satisfy, in name order, as an
`UnmetRequirement { name, range, reason }`. A requirement is met when an
extension of its name is registered at a version in its range, built in or
executable alike. Otherwise `reason` is `Unmet::OutOfRange { found }` when it
is registered at another version, `Unmet::Refused(reason)` with the first
refusal under its name when one was given and refused, and `Unmet::Absent`
when none was given. The host returns data and names no command; an adapter
renders it, with whatever it knows about how to satisfy one.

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
- **`hints`** are advisory, for adapters, and together state a whole
  command interface:
  - `positional`, the properties taken positionally, in order;
  - `env`, a property's default taken from an environment variable;
  - `body`, the property that is the document body, and `body_input`, where
    else it comes from: `flag` (`--body` only), `piped` (`--body`, else
    piped stdin), `editor` (`--body`, else piped stdin, else an editor at
    a terminal unless `--no-edit`, which the adapter adds) or
    `flag-or-editor` (`--body`, else an editor at a terminal unless
    `--no-edit`, which the adapter adds; stdin is never read). Absent, a
    required body is `piped` and an optional one `flag`;
  - `project`, the property naming the project: an optional flag the
    adapter fills from its own resolution when it is not given;
  - `flags`, per property: `long` respells its flag (`{"tags": {"long":
    "tag"}}` is `--tag`), `value_name` names its value in help, a list
    flag's `comma_separated: false` keeps `--tag a,b` one value,
    `multiple_values` lets one occurrence take several (`--from a b`),
    `hyphen_values` lets a value start with `-` (`--body "- a list"`) — the
    body's own flag included — and `short` gives a flag a one-character
    spelling as well (`{"message": {"short": "m"}}` is `-m x`, and `-mx`):
    an ASCII letter or digit, not `h` or `V`, which the command line keeps
    for help and version, and no two parameters of an operation sharing
    one, or the operation is no command. A positional or the body takes no
    short spelling;
  - `conflicts`, pairs that may not be given together, each an input
    property or an adapter flag — or, beside an `editor` or
    `flag-or-editor` body, the `no-edit` switch it adds (as may the names
    in `requires`, `required_unless` and `requires_one_of`);
  - `requires`, pairs `[a, b]` where `a` may be given only together with
    `b`, and `required_unless`, pairs `[a, b]` where `a` must be given
    unless `b` is — each side an input property or an adapter flag, as a
    conflict's is. A `required_unless` pair's `a` must be a property the
    input schema does not require, or the operation is no command;
  - `requires_one_of`, entries `[a, [b, …]]` where `a` may be given only
    together with at least one of the others, each name an input property
    or an adapter flag;
  - `adapter_flags`, flags that are the adapter's and set no property, each
    `{flag, help?, action}`: `ignored` (accepted, no effect — kept for
    callers that still pass it), `context` (`{key, value_name?}`: the
    flag's value becomes that call-context entry), `numbered`
    (`{property}`: print only that output property, its lines numbered;
    refused with `--format json`/`table`) or `value` (`{property}`: print
    only that output property, as given, on one line, or nothing when it
    is `null` or absent, whatever the format);
  - `local`, an operation that acts on the machine the adapter runs on: it
    writes files outside the plan repo, mutates a git repository or spawns
    a process (see [Workspace ports](#workspace-ports)). `mutates` still
    means only that it stages plan-repo writes;
  - `command`, where the operation sits and how it runs: `path` (its words
    — absent, `<group> <verb>`; one word, a top-level verb; none, no
    command), `aliases` of the last word, `about` (long help),
    `group_about` (the parent group's help line), `fails_when` (a boolean
    output property: when the output has it `true`, the command prints the
    output and then exits 1), `without_plan_repo` (the command runs with
    or without a plan repo), `warnings_on_stderr` (under `--format
    json` the command prints its output alone, never wrapped with its
    warnings, which go on stderr as in every other format — for commands
    whose JSON scripts read as a fixed shape), `exits_with` (an integer
    output property: once the output is printed, in any format, the
    command exits with its value when it is nonzero; never set beside
    `fails_when`, `exclusive-hints` otherwise) and `command_reference`
    (the adapter puts its command reference in the call context, as
    `adapter.commands`: see [The call context](#the-call-context)). A one-word `path` that
    names a group is that group's own command (see
    [The generated CLI](#the-generated-cli)).

  Every property a hint names must be a top-level property of the input
  schema — a `conflicts`, `requires`, `required_unless` or
  `requires_one_of` entry's may instead be one of the operation's adapter
  flags (or an editor body's `no-edit`), and a `numbered` or `value`
  flag's, `fails_when` and `exits_with` must be one of the output schema
  (`invalid-output-hint` otherwise). Every hint but `positional`, `env` and
  `body` arrived in host API `0.1.7`; an extension using one should require
  `^0.1.7`. `rdm` reads them to shape an operation as a command: see
  [The generated CLI](#the-generated-cli).
- **`renders`** lists the output formats — `human`, `table`, `markdown` —
  the extension renders this operation's output in itself (empty, and left
  out of the JSON, by default). Unlike a hint it is a promise the host acts
  on: `ExtensionHost::render(op, format, &output)` asks the extension, through
  `Extension::render(&RenderRequest { op, format, output, deadline })`, only
  for a declared format, and returns `None` for any other, so the adapter
  renders that itself. It is asked after the operation succeeded, with its
  output, and hands the extension no `Host`: rendering reads and writes
  nothing. The default `Extension::render` fails with
  `host.render-not-handled`. A render's deadline is the call deadline, and a
  transport fault while rendering makes the extension unavailable, as a
  faulted call does; the extension's own failure is `Error::Extension`. An
  executable extension renders through the protocol's `op/render`; one that
  declares `renders` should require host API `^0.1.1`.
- **`view`** (`false`, and left out of the JSON, by default) says the
  extension describes this operation's output in the shared rendering
  vocabulary itself: see
  [Describing output: the rendering framework](#describing-output-the-rendering-framework).
  It arrived in host API `0.1.7`.

### Describing output: the rendering framework

An extension does not write terminal text: it describes what an output
says, and the adapter renders that description, so every extension's
output reads alike. The vocabulary is `rdm_host::view`: a `View` is a list
of `Block`s —

- `heading { level, text }`: a heading, level 1 being the document's title;
- `fields { fields: [{ label, value }] }`: a record's metadata;
- `table { columns, rows, empty? }`: rows of cells, with the text to print
  when there are none;
- `list { items }`, `text { text }`, and `body { text }` (a document body,
  printed verbatim);
- `quote { text }`: quoted source text, such as what a review comment
  anchors to (`View::quote`). It arrived in host API `0.1.7`;
- `tree { items: [{ text, note?, children? }] }`: a hierarchy, such as a
  project's roadmaps and their phases (`View::tree`, `TreeItem`). It
  arrived in host API `0.1.7`;
- `hint { text, next?, label? }`: what to do next, `next` naming an
  operation and its input (`{ op, input }`) rather than a command line,
  since only the adapter knows which command runs an operation and how to
  spell its input. `label` names what a spelled step is (`Prev` for a step
  back, say; `Next` when absent): `View::hint_labelled(label, text, next)`
  builds one. It arrived in host API `0.1.7`.

An operation whose spec sets `view` is described by its extension:
`ExtensionHost::view(op, &output)` asks
`Extension::view(&ViewRequest { op, output, deadline })` after the
operation succeeded, as a rendering is asked — no `Host`, the call
deadline, a transport fault making the extension unavailable — and returns
`None` without asking for an operation that does not set it. The default
`Extension::view` fails with `host.view-not-handled`. An executable answers
the protocol's `op/view`. Any other operation's output is described
generically (`adapter::Generic::view`): an array of objects as a table, an
object as fields, an array of scalars as a list, a scalar as text, and
nothing as `(none)`.

`View::text(&spell)` and `View::markdown(&spell)` render a view. Blocks are
one blank line apart and every line ends with a line feed:

| Block | Text | Markdown |
|---|---|---|
| heading | `#` per level, then the text | the same |
| fields | `Label: value` lines | `- **Label:** value` lines |
| table | a header row and the rows, columns padded two spaces apart | a GFM pipe table, `\|` escaped and line breaks as spaces |
| list | one item per line | `- item` lines |
| text, body | as given | as given |
| quote | each line as `  > line` (`  >` when empty) | each line as `> line` (`>` when empty) |
| tree | one line per item, `├── ` (`└── ` for the last) before it, its children under `│   ` (`    ` below the last), a note as ` [note]` | nested `- **text**` lines, two spaces a level, a note as `` `note` `` after the text |
| hint | `<label>: <command>` (`Next` when unlabelled), else `Hint: <text>` | ``> **<label>:** `<command>` ``, else `> **Hint:** <text>` |

A table with no rows prints its `empty` text, or nothing. The `spell`
argument (the `Spell` trait) turns a hint's next step into the adapter's
command for it; `NoSpell` has none, so every hint prints its text. `--format
json` never goes through a view: JSON is the output itself. `--format table`
draws a view that is one table — a list's rows, say — and otherwise the
generic table of the output (or the extension's `renders` rendering, when
it declares `table`).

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
  optionally only those from or to one document. The table is built for the
  call, or kept between calls when the adapter says so
  ([below](#edges-kept-between-calls)).
- **Last changes.** `last_changes(project, &[DocRef])`, since host API
  `0.1.12`: the last commit that changed each document (its `Revision`: id,
  commit time and summary) and whether what is stored now differs from what is
  committed. Ask for a list's documents in one call. It is known only where
  the adapter keeps an index of the plan repo's history
  ([below](#last-commits-kept-between-calls)): the answer is `NotIndexed`
  where none is kept and `Reading` until its first walk is done, and neither
  is a failure.
- **Tags.** `tag_counts(project, kinds)`.
- **Contributed fields.** `contributed(kind, content)` returns the
  [contributed fields](#contributed-fields) that `content`, a document of
  `kind` the extension has read, holds: `Contributed { extension, field,
  value, problems }`, the value typed by the field's schema.
- **Workspace ports.** The repositories the caller attached, by role — see
  [Workspace ports](#workspace-ports): `repo_rev_parse`, `repo_read`,
  `repo_list` (every file beneath a directory at a revision, read from the
  object database; since host API `0.1.9`), `repo_read_object` (a listed file
  by its `id`, for one whose name is not UTF-8 and which `repo_read` therefore
  does not find; since host API `0.1.15`), `repo_diff`, `repo_merge_base`,
  `repo_current_branch`, `repo_reachable` (whether a branch, a
  remote-tracking branch, a tag or `HEAD` leads to a commit; since host API
  `0.1.15`) (the `changes` facet); `worktree_list`,
  `worktree_status`, `worktree_branch`,
  `worktree_head`, `worktree_resolve_commit`, `worktree_is_ancestor`,
  `worktree_merge_base`, `worktree_changed_paths`, `worktree_diff`,
  `worktree_common_dir`, `worktree_canonical_path` (the `worktrees` facet);
  and the recorded facts `repo_attached`, `repo_location`,
  `repo_distinct_error`, `repo_item`, `plan_location`. An absent facet
  fails with `NoRepository { role, facet }`.
- **Store port.** `read_path`, `path_exists`, `list_dir`, `write_path`,
  `delete_path`, `head`, `read_path_at`, `path_revisions`, and
  `resolve_revision` (a revision to its full id in the store's history, or
  `None`). `HostStore` turns
  these back into a `Store + VersionedStore`, so code written against the
  store traits (all of `rdm_core`) runs inside an operation unmoved, and a
  built-in extension gets no typed shortcut an executable one would lack.
  Its `commit` and `discard` do nothing: the host owns them.
- **Calls.** `call(op, input)` calls another operation through the host.
- **Slots of a page.** `fragments(&SlotQuery { slot, project, doc, docs, at
  })` asks the extensions whose manifests fill `slot` what they put there,
  for an operation that renders a page. It returns one `Fragment` for each
  that has something to show or failed: `Html`, `Docs` (for
  `search.result`, HTML by document) or `Failed { kind, message }`, in the
  order the extensions were given. The host calls each one's operation with a
  `SlotRequest` (the query, the extension's `mount` and the canonical
  `pages`) and takes a `SlotAnswer`, `{ html }` or `{ docs }`; `{}` is
  nothing to show. Only an unknown slot is an error. A host that mounts no
  pages asks nobody, and neither does a slot no extension fills. While a slot
  is filled, `put`, `delete`, `relocate`, the store port's writes and a
  `call` of a mutating operation are refused before anything is staged
  (`WriteInFragment`), so the page's own operation is not failed by it.
- **Warnings.** `warn(Warning { code, message })` records a problem the
  operation worked around — a namespaced code (`models.unknown-key`) and an
  actionable message. A successful top-level call returns every warning
  once, nested calls' included, in the order the host received them; a
  failed operation's warnings (and those of the operations it called) are
  dropped, even when its caller handles the failure; and a warning
  recorded while an event is delivered, including by an operation a
  handler calls, or while a slot is filled, is not recorded. `call` returns a bare output, so a caller
  never receives a nested call's warnings and cannot pass them on twice.
  The method is required: a `Host` cannot drop warnings silently.
- **Context.** `context()`: the call's [context](#the-call-context).
- **Deadline.** `deadline()`: the instant the request in progress — this
  operation call, or the event being handled — must be answered by. See
  [Deadlines and transport faults](#deadlines-and-transport-faults).

Store-port writes are not restricted to document paths: first-party
operations legitimately write `rdm.toml` (the `min_rdm_version` raise on
roadmap writes, `config.set`). A write to a non-document path is staged
without events. Governing what an executable extension may write is trust's
job (phase 5), not the store port's.

An extension fails with an `ExtensionError`: a code namespaced by the
extension (`tasks.task-not-found`), an actionable message, and a status
class (`invalid-input`, `not-found`, `conflict`, `refused`, `upstream`,
`internal`). `upstream` says that something outside this machine that the
operation needs, such as a git remote or a service, failed or did not answer. A
host error converts into one with `?`, as `host.<variant>`
(`host.reentrant`); a nested operation's own failure keeps its code.
rdm-server maps the class to an HTTP status in one place
(`ProblemDetail`'s `From<&ExtensionError>`): `invalid-input` 400,
`not-found` 404, `conflict` and `refused` 409, `upstream` 502, `internal` 500
with no
detail. The gates extension's refusals are its first user.

### Edges kept between calls

Reading a project's edges reads and parses every document in it. An adapter
that serves many calls over one plan repo keeps an `EdgeCache` and hands it to
each with `Ports::with_edge_cache(&cache)`. `rdm serve` does, one per server
(`AppState::edge_cache`), so `edge.list`, `link.backlinks`, `link.annotations`
and every page that lists what refers to it use it; an extension cannot tell.
The CLI hands over none and builds the table each time.

- **Checked on every read.** A read lists the project's documents and asks the
  store for each one's stamp (`Store::stamp`). A document whose stamp is the
  one its edges were read under is left alone. Any other is read, and parsed
  only when its text differs. So a write of another request or process, an
  editor's, a `git checkout` and a deletion all show in the next read, and no
  write has to say what it changed.
- **What a stamp is.** `FsStore` and `GitStore` give a file's length,
  modification time, change time and inode when both times are at least two
  seconds old, and the digest of its content when they are not. A later change
  always gives an old file a new change time, which no program can set back.
  The case that is left is a network filesystem whose clock runs more than two
  seconds behind the machine's: a change there can go unseen until the next
  one. Every other store gives the digest of the content.
- **Committed state only.** From its first write on, a call reads its edges
  past the cache: it sees what it staged, no other call does, and the cache
  never holds it.
- **Bounded.** At most 250,000 documents and edges are kept over all projects;
  the projects read longest ago go first. A project's table is replaced when a
  call has other kinds than it was read over.
- **Not a snapshot, as before.** A table read while documents change can hold
  one's edges from before the change and another's from after; the next read
  has both. A document whose edges were read is not one the call has read:
  only the documents a call reads or writes itself are checked for having
  changed when it writes them.

### Last commits kept between calls

`path_revisions` runs one `git log`, which is right for one document's history
and too slow for the dates of a list. An adapter that serves many calls over
one plan repo keeps a `HistoryIndex` and hands it to each with
`Ports::with_history(&index)`; `Host::last_changes` answers from it. The index
is built over a `CommitLog` (`rdm-kernel`), the port that gives the commits of
a range with what each one changed; `GitCommitLog` (`rdm-store-git`) is git's.
`rdm serve` keeps one (`AppState::history`) when the plan root is a git
repository, and starts the walk before it listens. The CLI's own commands hand
over none. `roadmap.list`, `roadmap.overview`, `roadmap.show`, `phase.list`,
`phase.show`, `task.list` and `task.show` answer from it: `last_changed` and
`uncommitted` in their output, absent without an index.

**Which commit is the last.** The newest entry of the document's own history,
as `revisions_of` and `rdm_kernel::history` list it:

- Of one path, it is what `git log -- <path>` shows first. From HEAD, a commit
  that has at the path what one of its parents has is passed by, to the first
  such parent; the first commit that differs from every parent there is the
  last. So a merge counts only when it differs from all its parents. Renames
  are not followed.
- Of a document whose kind has several layouts, it is the latest by commit time
  of the last commits of its paths there, the later-declared layout's when two
  are equal. An archived document's is thus the commit that archived it, or a
  later edit of the archive.
- A deleted document's is the commit that deleted it.

**When the history is read.**

- **Once whole, and nobody waits for it.** `HistoryIndex::start`, or else the
  first read, begins the walk on a thread of its own. Until it is done every
  read answers `Reading`.
- **Then only what is new.** Each read looks up HEAD. While it stands still no
  history is read. When it has gone forward, by a commit of the server, of the
  CLI or by a pull, the read takes in the new commits alone and answers with
  them. The commits are kept, not only the answers, because a merge can give a
  path nobody touched since an *older* commit as its last: the old answers
  cannot tell, and the kept commits can without reading them again.
- **Afresh when HEAD goes elsewhere.** After a reset, an amended commit or a
  switch to an unrelated branch, or when git no longer has the old HEAD,
  everything is dropped and walked again as the first time, with `Reading` as
  the answer meanwhile. An answer is never of another HEAD than the one the
  read found.
- **A failure is reported once.** The read after a failed walk returns its
  error, and the one after that begins another. New commits that could not be
  read are read again by the next read.

**What is uncommitted.** The log also gives the id of the content each commit
left at a path, so the index knows what HEAD has everywhere without reading a
tree. A document is uncommitted when the content at any of its paths now has
another id, or is there where HEAD has nothing, or the other way round: files
are compared, so it does not matter which session, editor or program wrote one.
The call's own staged writes count. A file is read again only when its stamp
([above](#edges-kept-between-calls)) is another; no `git status` runs. The
bytes are compared as they are, without line-ending conversion, as `rdm status`
does.

**What it costs.** Over a made-up history of 30,000 commits, 564 of them
merges, that each change one to three of 2,000 documents of about 500 bytes:

| | Median | 90th percentile |
|---|---|---|
| First walk, from `start` until a read is answered | 1,415 ms | |
| First read after one new commit | 14.7 ms | 17.0 ms |
| Read of all 2,000 documents, HEAD unchanged | 3.5 ms | 4.0 ms |
| The first such read, which reads every file | 32.9 ms | |

A release build, git 2.56.1, Apple M5 Max (18 cores), APFS, 2026-12-23,
one-minute load average 8.3 to 9.9. Each cell is the median of three runs; a
run has one walk, 20 new commits and 20 reads of every document. The read after
a commit asks for the document the commit changed; two runs of `git` are most
of it. To take them again, about 15 s a run:

```sh
cargo run --release -q -p rdm-devtools --bin rdm-measure -- \
  history-index --commits 30000 --documents 2000 --updates 20
```

## Workspace ports

An operation never runs git itself — except a local operation, which acts
on the adapter's own machine: under a server, the process's own cwd
is not the caller's checkout. The repositories beyond the plan repo reach
it as **workspace ports** the adapter attaches, in `Ports::workspace`
(`Ports::new(store, context).with_workspace(..)`; nothing by default), or
finds when an operation first reads a role
(`with_workspace_on_demand(&finder)`, a `FindWorkspace`):

| Role | `changes` facet (`ChangeSource`) | `worktrees` facet (`WorktreeRepo`) |
|---|---|---|
| `source` | the project's source repository, as `discover_source_repo` selects it | that repository's worktrees; `distinct_error` records why it was refused as distinct from the plan repo, if it was |
| `checkout` | the checkout the adapter was invoked in (its cwd) | the worktrees of `discover_distinct_project_repo(cwd, plan root)` |

Beside the facets the adapter records facts an operation reports from:
each role's `RepoLocation` (path, and whether it is a git checkout) or why
none was found; the plan item the checkout is a worktree for (`repo_item`,
read as `rdm review start` reads it: the rdm marker, else the branch name),
or why it could not be read; and where the plan repo is. These carry, for
instance, the `--applied-commit` refusal's "(which is not a git checkout)"
across the port, and the item `review.start` infers its plan from.

`HostChangeSource` and `HostWorktreeRepo` turn a role's facets back into
the kernel's traits, as `HostStore` does for the store, so
the worktrees extension's `RepoWorktreeProbe`, `resolve_review_source`
and the status-write composition run inside an operation unchanged. `rdm-cli`'s
`WorkspaceOwner` makes exactly the discoveries the commands make; both
the CLI arms and `rdm op call` use it, so a command and its operation
receive identical ports. It finds each role when the operation first reads
it, so an operation that reads none starts no git. It asks git where any one
directory is once per call, though the cwd, the plan root and the source may
be one directory; a later call asks again. `rdm serve` attaches, to every call a request
makes, the `source` role of the project the request names — only that
project's configured local `source.repo`, never the server's cwd, else the
note why there is none as its location — and where the plan repo is; it has
no checkout, so a `checkout` read fails with
`NoRepository { role, facet }`. Event deliveries may read the workspace.

An operation that reads the source repository at a revision its caller names
answers whoever may read from the server, unless it is local or changes
something. `repo_rev_parse` resolves a stash like any other commit, and
`repo_reachable` says whether a branch or tag leads to one. Asking it of what a
client's revision resolves to is not enough, since the client learns from the
answer whether there was a match: `stash^{/text}` finds a commit by its message,
and `stash~1` is one that a branch holds. So:

- take a name or an ID with nothing but `~`, `^` and digits after it, and check
  the commit the name or the ID stands for before walking from it;
- give a commit that nothing leads to the answer of one that is not there, in
  the same words;
- hold a revision that a document or the configuration recorded to the same, as
  a client may have written it.

An operation that has to keep working on such a commit at the command line, as a
review of a rebased change does, may hold revisions to these rules only when
[`adapter.access`](#the-call-context) is in the context, and read any commit
without it, as the built-in extensions do ([the policy](rest-api.md#policy)).

**Local operations.** An operation whose hints set `local` acts on the
machine the adapter runs on: it writes files outside the plan repo,
mutates a git repository or spawns a process. It runs in the adapter's
working directory and environment, which it reads from the process, and
resolves the paths it is given there. The plan root is a workspace fact
(`Host::plan_location()`). It does not read
`Host::repo_location(Checkout)` for its directory: the adapter would then
find a repository the operation finds itself. Its
effects are not part of the call's changeset and are not undone when the
call fails. An adapter serving remote callers never offers a local
operation. The hint is advisory to the host, which runs a local operation
for any caller; an adapter enforces it: `rdm serve` refuses every local
operation over `POST /ops/<name>` with `403`, naming the `rdm` command to
run at the server's shell (`docs/rest-api.md` § Operations).

## One top-level operation is one changeset

`ExtensionHost::call(Ports { store, workspace, context }, op, input)` is the
top-level call. It returns a `CallOutcome`: the operation's `output`;
`reports`, the `post-write` subscribers that failed; and `warnings`, what
the call's operations recorded through `Host::warn`.

- **Warnings.** Every operation of the call shares one list: a nested
  call's warnings land in it as it records them, an executable's own
  arrive with its `op/call` result (after those of any operation it called
  through `host/call`), and the outcome returns each once, in the order
  the host received it. An operation that fails — the extension's error, a
  transport fault, invalid output, a read-only operation that wrote —
  truncates the list back to where it stood when that operation began, so
  a handled nested failure contributes none; a failed top-level call
  returns `Err` and no warnings. `warn` while an event is delivered
  records nothing.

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

## Host operations

The plan repo's own version control — the session's changeset, merges,
remotes and session state — is not a document, and a call is one flush
into a changeset, so committing that changeset cannot be an ordinary
extension's operation: it would nest the machinery inside itself. The host
serves it instead, as **host operations**, which run only as a top-level
call.

- **The port.** `rdm_kernel::store::repo::PlanRepo` is the plan repo's
  version control as primitives: the session (`session_paths`, `session`,
  `continuity_advisory`), the status (`status_report(all)`), merges
  (`merge_in_progress`, `unmerged`, `abort_merge`, `resolve`), a commit of
  a `CommitTarget` (`Session`, `Changeset(id)` or `WholeTree`), a discard,
  and the remotes (`remotes`, `add_remote`, `remove_remote`, `fetch`,
  `sync_status`, `push`, `pull`). A store offers it through
  `VersionedStore::plan_repo`, `None` by default: `rdm-store-git`'s
  `GitStore` offers it; the in-memory and filesystem stores and the store
  port an extension is handed (`HostStore`) do not, so no extension
  reaches the repository through its store.
- **The `repo` built-in.** `ExtensionHostBuilder::repo_operations()`
  registers the host's own `repo` extension (`rdm_host::RepoExtension`),
  second after `kernel`, with 17 operations:
  `repo.{status,commit,discard,conflicts,resolve}`,
  `session.{id,journal,list,adopt,discard,gc}` and
  `remote.{add,remove,list,fetch,push,pull}`. As with `kernel`, an
  extension named `repo` is refused as a duplicate and one declaring one
  of their names as an operation conflict. `rdm` registers it in a `git`
  build, and so does the host `rdm serve` builds. The extension
  supplies their manifest and describes their output (`view`); it never
  runs one.
- **Served at top level.** `ExtensionHost::call` serves a host operation
  itself, without a call scope: it validates the input, takes the plan
  repo the store offers — or fails with `host.no-plan-repo` (class
  `refused`) when the store keeps no version-control state — runs the
  operation, and validates its output. Every one is `mutates: false`: it
  stages nothing, so the call commits and discards nothing in the store,
  and what it changes (a commit, a discard, a remote, a journal) it
  changes in the repository directly.
- **Never nested.** An extension's operation or event handler that calls
  one through `host.call` is refused with `host.top-level-only` (class
  `refused`) before it runs. Nothing ran, so the caller's call is not
  poisoned, and an extension that probes for one is not punished for it.
- **The session is the store's.** Every operation reads the session from
  the plan repo's own resolution — the one its writes journal under —
  never from its input or the call context. `repo.commit` and
  `repo.discard` act on that changeset; only `repo.commit`'s `changeset`
  names another (orphan recovery), and only `all` the whole tree.
- **`repo.commit` delivers `post-commit`** for the commit it lands, to the
  subscribers of the committed documents' kinds, its failures in
  `CallOutcome::reports`.
- **Not `local`.** They act on the plan repo's own repository, the one the
  store is, not on the adapter's machine. Whether a remote caller may run
  one is an adapter's policy, not the `local` hint: `rdm serve`'s is the
  `POST /ops/<name>` allowlist (`docs/rest-api.md` § Operations), which
  serves fetching, pulling, pushing and listing remotes only with
  `--allow-sync`, and never adding or removing one.

## Deadlines and transport faults

Every request the host sends an extension has a deadline, carried by the
call scope it is handed and readable as `Host::deadline()`:

- **An operation call** is due `call_deadline` after it starts:
  `DEFAULT_CALL_DEADLINE` (60 s), or what
  `ExtensionHostBuilder::call_deadline` sets (`ExtensionHost::call_deadline`
  reads it).
- **An event** is due `event_deadline` after its delivery starts:
  `DEFAULT_EVENT_DEADLINE` (10 s), or `ExtensionHostBuilder::event_deadline`.
- **Each request has its own clock.** A nested call gets a fresh deadline,
  and its caller's clock stops while it runs: the caller's deadline moves
  back by the time the nested call took, even when that is longer than the
  caller had left, so the extension that was slow is the one blamed.
  `Host::deadline()` reads the moved deadline. An executable extension's
  deadline also moves back by the time the host spends answering each of
  its other `host/*` requests, and its `DeadlineExceeded` reports its own
  time, without them.
- **Waiting for a shared process is nobody's own time.** Under a server, a
  call can wait for its turn with an executable extension's process
  ([below](#executable-extensions-under-a-server)). The wait itself ends at
  the call's deadline; when the turn comes, the child has its whole deadline
  from there. A subscriber's wait (`Extension::take_wait()`) is left out when
  its answer is judged by the event deadline. So one request takes at most
  two deadlines, and what its nested calls take.
- **A slot of a page has a fixed deadline.** The page waits for it, so
  nothing moves it back: not the calls the extension makes, not the host's
  answers, not the wait for a shared process, and a lazy start counts too.
  `Host::deadline_is_fixed()` is true meanwhile. It is due
  `fragment_deadline` after it is asked (`DEFAULT_FRAGMENT_DEADLINE`, 3 s;
  `ExtensionHostBuilder::fragment_deadline`), and an operation it calls is
  due by then too; one called later is refused unsent (`CallNotServed`).
  Waiting for a shared process ends at half the time left, so a child that
  gets its turn has at least the other half.
- **All the slots of one call have a budget**, `fragment_budget`
  (`DEFAULT_FRAGMENT_BUDGET`, 6 s): each gets the lesser of its deadline and
  what is left, and once less than half a deadline is left the remaining
  extensions are not asked and fail as `TimeSpent`. So executables hold a
  page up for no longer than the budget. The caller's own clock stops
  meanwhile.

How a deadline is enforced depends on the transport:

| | Operation call | Event | Slot of a page |
|---|---|---|---|
| Built-in | advisory: not judged | judged when the answer arrives: `DeadlineExceeded`, the answer discarded | advisory: a late answer is used |
| Executable | the child is stopped: `Error::DeadlineExceeded` | the child is stopped: `SubscriberFailure::DeadlineExceeded` | the child is stopped: a fragment that failed as `Deadline` |

A built-in runs on the caller's thread and cannot be preempted. Judging its
operation calls by the call deadline would change what existing first-party
commands do, so for a built-in the call deadline is advisory only.

**Transport faults.** After every `call` and every `event`, the host asks
the extension `take_fault()`. A built-in has no transport and reports none
(the default). An executable extension reports a `Fault`:
`DeadlineExceeded { deadline_ms, elapsed_ms }`, when it stopped a child that
missed its deadline, or `Crashed { message }`, when the child exited, closed
its output or broke the protocol. A fault overrides whatever the call
returned:

- on an operation call it fails with `Error::DeadlineExceeded { extension,
  op, deadline_ms, elapsed_ms }` (`host.deadline-exceeded`) or
  `Error::ExtensionCrashed { extension, op, message }`
  (`host.extension-crashed`), both class `internal`. Every write is
  discarded with the top-level call; a nested call that faults after its
  subtree wrote poisons it, as any failing nested call does;
- on an event it is the subscriber's `SubscriberFailure::DeadlineExceeded`
  or `Crashed`, a refusal for `pre-write` and `validate` and a report for
  `post-*`;
- for a slot it is a `Failed` fragment of kind `Deadline` or `Crashed`; the
  page is answered without it. An extension that overran one slot is not
  waited for in the call's others: they fail as `Unavailable`.

Either way the extension is unavailable for the rest of the host's life
(fail closed, as a built-in's panic is): a later call into it fails with
`ExtensionUnavailable` before anything runs, and a later event that should
reach it fails as `Unavailable`.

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
| `post-commit` | after a commit lands (`repo.commit`) | no |

```json
{ "event": "validate", "kinds": ["task", "phase"], "detail": "refs" }
```

An extension has at most one subscription per event, and each names at
least one kind; a subscription to a kind the host does not register refuses
the extension at registration.

### The payload

Each subscriber is sent an `Event`: `event`; `operation`, the top-level
operation (absent for `post-commit`), which for a write made through an
HTTP route is the route's (`web.task-update`), not the one it calls
(`task.update`); `context`; `changes`, only those of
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
  the generated commands, `rdm commit` among them, print each as
  `warning: …` on stderr.
- **A built-in command that writes delivers its events to trusted
  executables too**: `rdm task update` and the rest run on the full host, as
  the same write through `rdm op call` does. [Required
  extensions](#required-extensions) lists the few changes that raise no
  event.
- **`post-commit` fires after the git commit**, not after the flush: the
  host operation `repo.commit` delivers it once its commit lands, in all
  three modes and only when a commit was made, wherever it is called:
  `rdm commit`, `rdm op call repo.commit`, `POST /ops/repo.commit`. `rdm
  commit` runs on the full host, so a trusted executable that subscribes
  receives it. An adapter that makes a commit itself calls
  `ExtensionHost::committed(ports, &CommitInfo { id, paths })`.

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
  its answer when it arrives; see
  [Deadlines and transport faults](#deadlines-and-transport-faults).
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
`ContextError::InvalidKey`. Values are JSON. The `gates` extension reads
`gate.override`: the string reason of an operator's override of the
`reviewed` gate (the commands' `--override-gate <reason>`), recorded against
the context's actor (`ReviewedGate::from_context`). `task.update` and
`phase.update` refuse up front an override that is not a string, is given
without status `reviewed`, or has no actor, then reach the gate through the
`gate.check` operation, which reads the same context, and stamp its
decision.

The host operations ([Host operations](#host-operations)) read two entries
naming remotes, both strings the adapter sets from its configuration:
`repo.status-remote`, the remote `repo.status` reports sync against, and
`repo.default-remote`, the one `remote.fetch`, `remote.push` and
`remote.pull` use when their input names none. Which remote each is, is
rdm-core's rule (`config::ConfiguredRemotes`): `repo.status-remote` is the
plan repo's own `rdm.toml` `remote.default` only, so a global default never
changes what `rdm status` reports or fetches, and `repo.default-remote` is
that, else the global config's `remote.default`. Every adapter sets both
through `rdm_host::repo_ops::with_remotes`: the CLI in every call context
it builds, its generated commands' and `rdm op call`'s (where a
`--context` entry overrides it), and `rdm serve` in each `/ops` call's,
reading the config on each call. Without the entry,
`repo.status` reports no sync and fetches nothing, and a remote operation
given no name is refused (`repo.no-remote`, class `invalid-input`).

An adapter writes `adapter.commands` (`rdm_host::adapter::COMMANDS_CONTEXT`;
its namespace names its writer, since any operation may ask for it) for a
command whose `command` hint sets `command_reference`: every operation
registered with the adapter's full host, trusted executables' included, in
registration order, each beside the command that runs it there, as
`[{"operation", "command"}]` — `command` the words after `rdm` (`"task
create"`, `"list"`), or `null` for an operation no command runs. An adapter
that does not set it leaves the operation to judge what to do without it.

An adapter writes `adapter.format` (`rdm_host::adapter::FORMAT_CONTEXT`) to
say how it prints an operation's output: `{"operation", "format"}`, the
top-level operation it runs and `human`, `json`, `table` or `markdown`. Every
generated command sets it, to the format `--format`, the environment and the
config resolve to; `rdm op call` and `rdm serve` do not. The context is one
for the whole top-level call, so a nested operation sees the outer command's
entry too, though its own output goes to its caller. An operation therefore
reads the entry through `rdm_host::adapter::printed_format(context, op)`,
which answers the format only when the entry names `op` and the format is
one of the three that describe the output instead of printing it whole.
`review.list` and `review.requests` use it to skip locating comments for a
list that shows no positions.

An adapter that serves pages writes `adapter.uncommitted`
(`rdm_host::adapter::UNCOMMITTED_CONTEXT`) to say what the changeset it
writes to holds that is not committed. It has two forms: `{"files":
[{"path", "change"}]}`, sorted by path, `change` being `added`, `modified`
or `deleted` as `repo.status` spells it and the list empty when everything
is committed; and `"unreadable"`, when the adapter could not tell. `rdm
serve` sets it for a `GET` route answering in `text/html`, and for the
layout such a page is put in, when its host has the plan-repo operations and
its plan root is a git repository; it is absent from every other call. It is
what was on disk when the request began. The entry exists because an
extension cannot call `repo.status` itself: the plan-repo operations run at
top level only. Read it with `rdm_host::adapter::uncommitted(context)`,
which takes a malformed entry as none.

One that lets its callers synchronise the plan repo with a git remote writes
`adapter.sync` (`rdm_host::adapter::SYNC_CONTEXT`) for the same calls, to say
how far it is from its default remote as of the last fetch. It has four forms:
`{"known": {"remote", "branch", "ahead", "behind"}}`; `{"unknown":
{"remote"}}`, when the remote was never fetched, has no such branch, or the
plan repo is on none; `"no-default"`, when no default remote is configured; and
`"unreadable"`. `rdm serve` sets it only when it runs with
[`--allow-sync`](rest-api.md#syncing-with-a-remote), and it never asks the
remote. Read it with `rdm_host::adapter::sync(context)`, which takes a malformed
entry as none.

An adapter that decides what each caller may do writes `adapter.access`
(`rdm_host::adapter::ACCESS_CONTEXT`): the highest level the call's request
can use, `"read"`, `"write"`, `"commit"` or `"sync"`, each including the ones
before it. `rdm serve` sets it for every call. Where an
[authorization hook](rest-api.md#authorization-hook) decides, a `GET` route
answering in `text/html` is told the highest level the hook would allow for a
later request, and every other call the level this one was allowed. The level is
there only for a page to leave out a control that would be refused: what the
request may not do is refused where it is done
([Guarding calls](#guarding-calls)). Read it with
`rdm_host::adapter::access(context)`, which takes a malformed entry as none.

That the entry is there, whatever it holds, says that the call answers somebody
other than the user of this machine. Operations hold back
[source commits that no branch or tag leads to](rest-api.md#policy) by it, and
nothing in a call without it, since the command line sets none. So an adapter
that serves others must set it on every call.

## Re-entry is refused

An extension calls another only through `host.call`. A call into an
extension already on the call stack — itself, or one further out — is
refused with `Reentrant { op, extension, stack }` before anything runs.
Calling another extension, or the same one again after it returned, is
allowed.

Filling a slot is no exception, but there the extension is skipped rather
than refused: `fragments` leaves out one that is on the call stack, being the
caller or waiting for it. So an extension whose operation calls the one that
renders a page gets the page without its own fragments. Slots do not nest:
asked while a slot is being filled, or from an event handler, `fragments`
returns nothing.

## HTTP routes and assets

An extension contributes HTTP routes and static files to `rdm serve` by
declaring them in its manifest (host API `0.1.8`; one that does should
require `^0.1.8`). Nothing about them is particular to a transport: a
built-in and a trusted executable declare and answer them alike. Rust
types: `rdm_host::http`.

### Routes

A route names the operation that answers it:

```json
{
  "method": "GET",
  "path": "/projects/{project}/graphs/{graph}",
  "op": "acme.graph-page",
  "produces": ["text/html", "application/json"],
  "cookies": ["acme_zoom"],
  "context": { "gate.override": "override_gate" },
  "page": { "document": "graph" }
}
```

- **`method`** is `GET`, `POST`, `PUT`, `PATCH` or `DELETE`. A `GET` route's
  operation must be `mutates: false`; a server answers `HEAD` with it.
- **`path`** starts with `/`; each segment is a literal, a `{param}` or, last
  only, a catch-all `{*rest}`. Segments are matched percent-decoded. A
  literal wins over a parameter, and a parameter over a catch-all.
- **`op`** is one of the manifest's own operations, and not a `local` one.
- **`produces`** lists the media types it answers in, best first; the server
  negotiates over them and gives the operation the winner. A route that does
  not say answers in `text/html`, `application/hal+json` and
  `application/json`, in that order, so its operation must handle all three.
- **`cookies`** names the cookies the operation reads and may set. No other
  cookie reaches it.
- **`context`** maps a call-context entry to the property of a JSON body it
  is taken from, when that property is a string: the `web` extension's
  `PATCH` of a task takes `gate.override` from `override_gate` so. The
  `repo.` and `adapter.` namespaces are refused.
- **`page`** says the route is the canonical page of a kind of document
  (`{"document": "<kind>"}`) or of a source location (`"source"`); see
  [Canonical pages](#canonical-pages).
- **`title`** (host API `0.1.11`) says a `GET` route that answers in
  `text/html` is a page of the extension's own, and names it. It is not
  blank and holds no control character. See
  [Extension pages](#extension-pages).

The operation's input is a **`RouteRequest`** — `method`, `path`, `mount`
(where the extension's paths start), `params`, `query` (ordered pairs),
`media_type`, the declared `cookies`, the `body` (`text`, or `base64` when it
is not UTF-8, with its `media_type`) and `pages` — and its output a
**`RouteResponse`**: `status`, `headers`, `cookies` and `body`.
`rdm_host::http::{request_schema, response_schema}` are their schemas, for
the operation's spec. The host checks the response whatever the operation's
output schema says, and one that fails is invalid output, which writes
nothing:

- the status is from `200` to `599`, and a `301`, `302`, `303`, `307` or
  `308` has a `location`;
- the headers are among `cache-control`, `content-disposition`,
  `content-language`, `etag`, `last-modified`, `link`, `location`,
  `retry-after` and `vary`, in any case — so no route can send a CORS
  header, or one of the server's own — and each value is visible ASCII and
  spaces;
- a cookie set is a declared one. The server percent-encodes its value and
  adds `Path=<mount>` (`/x/acme`; `/` for an extension mounted at the root),
  `SameSite=Lax` and `HttpOnly`;
- a body has a `media_type`, `type/subtype` with any parameters, which is
  sent as the content type, and exactly one of `text` and `base64`.

**Serving one is one top-level call.** `ExtensionHost::serve_route` runs the
operation as [`call`](#one-top-level-operation-is-one-changeset) does, with
the same events and one changeset, and one more rule: a response whose
status is `400` or more discards what the call staged, as a failure does. A
`3xx` keeps it, so a form that redirects back with an error must not have
written. The `RouteOutcome` says whether anything was written. A route
cannot reach the [host operations](#host-operations) (`repo.*`, `session.*`,
`remote.*`), which run only as a top-level call.

### Assets

An asset is a file whose content is in the manifest: a literal `path`, a
`media_type`, exactly one of `text` and `base64`, and optionally `max_age`
in seconds. The server answers it without calling the extension, with a
strong `ETag`, `Cache-Control: public, max-age=<n>` (`no-cache` without
`max_age`), and `304` to a matching `If-None-Match`.

### Mounting

A server gives its host builder an `HttpMounts`: the patterns it keeps for
itself, and where each extension is mounted, `/x/<extension>` unless it says
otherwise. `rdm serve` mounts the `web` built-in at `/`, and everything else
under `/x/`. No configuration mounts an executable elsewhere.

Paths belong to whoever claims them first: the server's own, then each
extension's in the order the extensions are given. An extension with a route
or an asset that could answer a path already claimed, whatever the method, is
refused whole as `RouteConflict`, naming the path and its owner. A host built
without `HttpMounts` — the CLI's — serves nothing and refuses nobody for a
path.

`ExtensionHost::resolve(method, path)` finds what answers a request: a route
with its parameters, an asset, the methods the path does have, or nothing.

### Canonical pages

`ExtensionHost::pages()` is the table of where documents are linked, built
from every route that declares a `page`, and every `RouteRequest` carries it.
`Pages::document(project, doc)` is the contributed page of the document's
kind — the route's parameters after `{project}` filled in order from the
segments of the document's ID — or, without one, the server's generic page.
`Pages::source(project, target)` is the page of a code location, if an
extension contributes one. So the pages of `/docs`, of the `web` extension
and of any other link a document at the same place, and an extension that
contributes the page of a kind is linked from all of them.

`Pages::history(project, doc)` is the page of
[the document's history](rest-api.md#a-documents-history), a view of its
generic page whatever page is contributed for its kind. A plan repo may have
no history, so link to it only when `Host::head` answers.

`Pages::navigation(project)` lists the titled routes a page can link to,
under their titles, in the order the extensions were given: those whose path
has no parameter and, on a page of a project, those whose only parameter is
`{project}`, filled. A titled route with any other parameter is not listed,
since nothing could fill its link, nor one that is a `page`, which documents
link to already.

### Slots

A slot is a place on `web`'s project pages that other extensions may fill.
An extension names it in its manifest's [`slots`](#manifest) with the
operation that fills it, which the host calls with a `SlotRequest` when the
page is asked for as HTML ([`fragments`](#the-host-an-extension-sees)); a JSON
or HAL answer asks nobody.

| Slot | Where | Sent, besides `slot`, `mount` and `pages` |
|---|---|---|
| `task.aside` | a task's page, before "Referenced by" | `project`, `doc` (`task/<slug>`), `at` when an earlier revision is shown |
| `phase.aside` | a phase's page, likewise | `project`, `doc` (`phase/<roadmap>/<stem>`), `at` |
| `roadmap.header` | a roadmap's page, under its facts | `project`, `doc` (`roadmap/<slug>`), `at` |
| `nav` | every page, under the breadcrumbs, after the links to the extensions' [pages](#routes) | `project`, when the page has one |
| `search.result` | each hit of a search, with its snippet | `project`, and every hit in `docs` |

```json
{ "slot": "task.aside", "project": "p", "doc": "task/fix-it", "mount": "/x/acme",
  "pages": { "documents": {}, "fallback": "/projects/{project}/docs/{kind}/{id}" } }
```

The answer is `{ "html": "<p>…</p>" }`, or `{}` when there is nothing to show:
the page then holds no trace of the extension. `search.result` is asked once
for the whole page, not once per hit, and answers `{ "docs": { "task/fix-it":
"<p>…</p>" } }`, by the labels it was sent.

- **Marked.** Each fragment stands in an element that names its extension
  (`<section class="ext-fragment" data-ext="acme">`), with the name visible.
  Fragments keep the order the extensions were given in, the built-ins
  first.
- **Not sanitised.** The HTML goes into the page as it is, so it can bring
  scripts, and nothing escapes for the extension: it must escape what it did
  not write itself. A script or a stylesheet is an [asset](#assets) of the
  extension's, linked below its `mount`; one that keeps a fragment fresh
  fetches a route of its own.
- **A failure is a notice.** An extension that fails, crashes, is busy or
  takes too long ([Deadlines](#deadlines-and-transport-faults)) leaves
  a line in its place that says so, and the page is answered with its own
  status. The error itself, which may name files, is not shown: `rdm serve`
  prints it as a `WARN:` line.
- **It costs the page time.** The page waits for each extension it asks, 3 s
  at most and 6 s for all. A page asks for its own slot before `nav`. So a
  slow extension costs every page that asks it 3 s until it is mended or
  untrusted, and one that needs longer than that to start is stopped each
  time and never gets going from a page alone.

### Extension pages

A titled route is a page of the extension's own. Its operation answers with
the page's main content only, `<h1>` included, and `rdm serve` puts that in
the layout of the other pages, with the title in the tab and the breadcrumbs,
the project's links when the path or the query names a `{project}`, and the
[navigation](#canonical-pages), which marks the page as the current one.

```json
{ "method": "GET", "path": "/projects/{project}/board", "op": "acme.board",
  "produces": ["text/html", "application/json"], "title": "Board" }
```

- **What is wrapped:** a `text/html` answer in UTF-8 whatever its status, so
  the extension's own "no such board" page is in the layout too. It keeps its
  status, cookies and headers but `etag` and `last-modified`, which would
  describe the content alone.
- **What is not:** another media type, a redirect, an answer without a body
  or not in UTF-8, and every route without a title: a fragment a script
  fetches should have none.
- **Two top-level calls.** The layout is called after the route's operation
  has answered. So the extension may fill `nav` on its own page, and the
  slots of the layout have a budget of their own.
- **Scripts and styles.** The content links the extension's own
  [assets](#assets) below its `mount`. As with a [slot](#slots), nothing
  sanitises it.

The layout is an operation, which the server's embedder names
(`ServerHost::layout`); `rdm serve` names the `web` built-in's, `web.layout`.
It takes a `LayoutRequest`, `{ title, extension, content, path, project?,
pages }`, and answers `{ html }`, the whole document (`rdm_host::ui`). In a
build without `web`, or when the layout fails, the page is in a plain frame of
the server's own: the title, the content and a link home.

## Guarding calls

`ExtensionHostBuilder::call_guard` gives the host a check it makes before
every extension operation it runs, at every depth: a top-level call, a
route's operation, and each `host.call` under either, by a built-in or an
executable. The check sees the operation's spec and its validated input, and
returns why the call is not served, or nothing. A refusal is
`Error::CallNotServed { op, reason }`, code `host.call-not-served`, class
`refused`: the operation does not run and nothing is poisoned, so a caller
may handle it. The CLI installs none.

`rdm serve` always installs one. It refuses `local` operations, which act on
the server's machine, and a `project.update` whose `source_repo` is not
plainly a remote URL; see [the server's policy](rest-api.md#policy). The
guard covers operations, not what an extension does itself: a trusted
executable that writes `project.md` through the store port, or opens a file
an HTTP client named, acts with the authority the user gave it.

`Ports::without_writes(reason)` is the check of writes themselves, for one
call that may not make any, whatever its operations declare. It refuses with
the same `Error::CallNotServed`:

- an operation that declares `mutates`, at any depth, before it runs: a
  caller may handle that, and nothing is poisoned;
- a write that any other operation makes through the host, where it would be
  staged. That dooms the whole top-level call: it fails naming the operation
  that wrote, even when the extension handled the refusal, and nothing is
  staged.

A write while a slot is filled or an event is handled fails as it does in any
call. The host's own operations (`repo.commit`) stage nothing in the store and
are not refused; the adapter decides which it serves. Like the guard, this
contains only what goes through the host.

## The kernel's operations

The built-in `kernel` extension offers the kernel's own queries, all
read-only, written only against `Host`:

| Operation | Input | Output |
|---|---|---|
| `doc.list` | `{project, kinds?, tags?, where?: [{field, equals}]}` | `[{kind, id, path, tags, entries: [{key, text, value}], body, contributed?: [{extension, field, value, problems?}]}]` |
| `doc.get` | `{project, kind, id, at?}` | that document object, or `null` |
| `doc.history` | `{project, kind, id, before?}` | `{kind, id, path, uncommitted, revisions: [{sha, committed_at, summary, path, moved_from?, problem?, diff}], next}`, or `null` |
| `edge.list` | `{project, source_kind?, target_kind?, rel?, field?, from?, to?}` | `[{source, target, rel, locator}]` |
| `doc.tags` | `{project, kinds?}` | `[{tag, count, kinds: {kind: n}}]` |

Each entry keeps its source `text`; its `value` is the field's value when it
is a single YAML scalar — aliases followed, quoting and block styles
decoded — else null. `where` compares that value. `from`/`to` and `source` are
`<kind>/<id>`; `target` is the `rdm:` link. `locator` says where the link is
written: `{in: "body", start, end}`, `{in: "part", part, start, end}` or
`{in: "field", path, part?}`.

`doc.history` is the committed history of one document of any kind, newest
first.

- **One entry per commit that changed the document**, in any of its kind's
  layouts: the document as it was after that commit, which is what `doc.get`
  gives `at` its `sha`. `path` is where the commit left it, null when the
  commit removed it, and `moved_from` where it was before when the commit
  moved it. Renames are not followed: the list begins at the rename.
- **The order is that of `git log`** for the file of each layout, whatever the
  commit times say. A commit that changed the document in two layouts, as a
  move does, is after what came before it in both and before what came after;
  times only order what two layouts have between two such commits.
- **`diff` is against the next older entry**, not against a git parent: the
  hunks of a unified diff, without a file header. The oldest entry adds the
  whole document, and the diffs applied oldest to newest give the text
  committed last. Where a merge joined two branches that both changed the
  document, their commits follow one another in the order of `git log`, so a
  diff between two of them also shows what the other branch did not have. A
  text that is not UTF-8 has U+FFFD for each bad sequence.
- **`problem`** says why `doc.get` cannot read the document at that commit;
  the entry has its diff all the same.
- **The outer `path`** is where the document is now, null when it is no longer
  stored, and `uncommitted` says whether it is now otherwise than HEAD has it.
  A document never committed has no `revisions`. The answer is `null` only
  when there is neither a document nor a commit that ever had one.
- **Paging.** A page holds at most 20 revisions, and ends early rather than
  hold more than 1 MiB of diffs, unless one diff alone is larger: every diff
  is whole. When older revisions remain `next` is the last `sha` listed, to be
  given as `before`. A `before` that is no commit of the document is refused
  as invalid input, `kernel.unknown-revision`.
- A plan repo without history, no git repository or one with no commit, is
  refused with class `not-found`.

## Built-in extensions

Two built-ins are the host's own, in `rdm-host`: `kernel` ([The kernel's
operations](#the-kernels-operations)), always registered, and `repo`
([Host operations](#host-operations)), registered by
`ExtensionHostBuilder::repo_operations()`. Every other built-in extension
is a crate implementing `rdm_host::Extension`, named
`rdm-ext-<name>`, depending on `rdm-host`, `rdm-core`, `rdm-kernel` and
`rdm-extkit`.
**Extension crates never depend on each other**: one that wants another's
behaviour calls its operations through `host.call`, or publishes a thin
client over it, so the built-in path grows no coupling the executable path
cannot have. They may share `rdm-extkit`, which is not an extension: it is
the glue every family needs — input decoding, `FromStr` parsing, output
serialisation, the one core-error class table, schema fragments, the one
rule for which revisions of the source repository are read for whom
(`source::CallerSource`, the repository as a call's caller may name revisions
in it, with `source::resolve` and `source::refuse_unreachable`), the one
helper through which an extension reads plan items over the host
(`items::PlanItems`, with `Hosted` for a direct caller's store and a
stand-in item extension behind its `test-support` feature), the
status-write environment over the workspace ports, the one preparation of a
status write (`status::prepare_write`, which `phase.update` and
`task.update` — and so `rdm phase update`/`rdm task update` — run, calling
`worktree.status` through the host), and a
recorded/replayed source for reads that share the host handle with a write.
`Kit::warning(code, message)` builds a warning namespaced like its errors
(`<ns>.<code>`), so an operation warns with
`host.warn(KIT.warning("unknown-key", message))` (through a `HostStore`,
`store.host().warn(…)`); the models extension warns so of each key in a
`[models]` table it does not know, which it ignores.

Each is compiled into `rdm` as a cargo feature of `rdm-cli`, on by default,
and registered in `rdm-cli/src/extensions.rs` under `#[cfg(feature = …)]`.
`rdm-ext-runs` also depends on `rdm-transcript`, the transcript reader.
`rdm-ext-worktrees` also depends on `rdm-git`, for the code-repository
compositions behind its local operations (`worktree.add`, `worktree.list`,
`worktree.current`, `worktree.remove`, `worktree.prune`,
`worktree.throwaway`, `worktree.throwaway-remove` and `verify.run`), which
the `rdm worktree` and `rdm verify run` commands run; its other
operations read git only through the host's workspace ports.
`rdm-ext-agents` also depends on `rdm-process`, to run an agent's program or an
editor command with a time limit. Its local operations run `tmux`, `claude` and the editor commands
the user configured, and start `codex` and `pi` in a tmux window. They keep their
records in the user's state directory and read the `[agents]` table of the global
configuration. Of the plan repo, `agent.launch` reads `rdm.toml` through the
host's store, only to refuse an editor command there:

| Crate | Feature | Operations |
|---|---|---|
| `rdm-ext-tasks` | `ext-tasks` | `task.*` (including `task.get`, `task.records`, `task.stamp-review`, `task.fold-into`) |
| `rdm-ext-projects` | `ext-projects` | `project.*`, `config.*`, `verify.resolve`, `describe.show` |
| `rdm-ext-models` | `ext-models` | `model.resolve`, `model.show`, `model.agents`, `model.step` |
| `rdm-ext-search` | `ext-search` | `search.query`, `backlog.report`, `tag.list` |
| `rdm-ext-plans` | `ext-plans` | `plan.*` |
| `rdm-ext-runs` | `ext-runs` | `run.*`, `cost.session`, `cost.report` |
| `rdm-ext-links` | `ext-links` | `link.*`, `migrate.links` |
| `rdm-ext-roadmaps` | `ext-roadmaps` | `roadmap.*` (including `roadmap.get`, `roadmap.records`, `roadmap.promote`), `phase.*` (including `phase.get`, `phase.stamp-review`), `tree.show` |
| `rdm-ext-reviews` | `ext-reviews` | `review.*` (including `review.annotations`) |
| `rdm-ext-agent-config` | `ext-agent-config` | local: `agent-config.emit` |
| `rdm-ext-gates` | `ext-gates` | `gate.check` (`validate` on `phase`, `task`) |
| `rdm-ext-web` | `ext-web` | `web.*`, one for each HTTP route of the project pages, and `web.layout`, which no route has ([Extension pages](#extension-pages)); no command (see below) |
| `rdm-ext-worktrees` | `ext-worktrees` | `review.source`, `worktree.status`; local: `worktree.add`, `worktree.list`, `worktree.current`, `worktree.remove`, `worktree.prune`, `worktree.throwaway`, `worktree.throwaway-remove`, `verify.run` |
| `rdm-ext-guidance` | `ext-guidance` | `guidance.list`, `guidance.show` |
| `rdm-ext-citations` | `ext-citations` | `citation.to`, `citation.from`, `citation.list`, `tour.show`, `tour.page` (the route of [its page](tours.md#the-page)) |
| `rdm-ext-agents` | `ext-agents` | local: `agent.launch`, `agent.list`, `agent.focus`, `agent.stop`, `agent.register`, `agent.unregister` |

An operation body decodes its input, makes the same `rdm_core` calls the
command's arm makes, and builds the same `rdm_core::json` value. Where an
arm composed more than that, the composition lives in the extension's
crate (or, for an adapter-only composition, in the adapter) and both call
it. Parity is held binary against binary by the `op_parity` test
target (see [First-party operations](#first-party-operations)).

A family moved out of `rdm-core` (step 7 of the
[migration](extension-architecture.md)) keeps its logic in its own crate
instead, and both the command and the operation call that crate. Runs are
the first: the `run.*`, `cost.session` and `cost.report` operations call
`rdm_ext_runs`' own functions, not `rdm_core`, and the `rdm run` and
`rdm cost` commands are generated from those operations and exist only
when the `ext-runs` feature compiles the crate in. Agent-config followed: `rdm
agent-config` is generated from the agent-config extension's local
`agent-config.emit` and exists only with the `ext-agent-config` feature.
Search
followed, then model policy: `rdm model` is generated from the models
extension's operations and exists only with the `ext-models` feature, as
`rdm project` and `rdm config` are from the projects extension's and exist
only with `ext-projects`. Model policy is also the first
family other extensions reach through the host rather than by linking it:
`run.round` checks its step with `model.step`, and `agent-config.emit`
asks `model.agents` which model-specific agents to render, so
`ext-runs` and `ext-agent-config` each imply `ext-models`.

Gates followed (`extract-review-workflow` phase 1), and are the first
family with a `validate` subscription. `rdm-ext-gates` holds the `reviewed`
transition gate: `phase.update` and `task.update` reach it through the
read-only `gate.check` operation rather than by linking it, and its
`validate` subscriber on `phase` and `task` checks any host-run changeset
that moves an item into `reviewed`. `rdm phase update`/`rdm task update` run
`phase.update`/`task.update` through the extension host, so they reach the
gate the same way, as do the web extension's phase and task routes. See
[`docs/core-enforced-gates.md`](core-enforced-gates.md).

Reviews followed (`extract-review-workflow` phase 2): `rdm review` is
generated from the reviews extension's operations and, but for `rdm review
source`, exists only with the `ext-reviews` feature, and the web extension's review
routes call its operations. `link.backlinks` reaches the review
comments anchored on a code location through the read-only
`review.annotations` operation rather than by linking the crate; with no
extension offering it, a code location's backlinks are its document links
alone.

Worktrees followed (`extract-review-workflow` phase 4): `rdm-ext-worktrees`
holds the worktree probe, the review-source pin, the worktree side of a
status write, the `rdm worktree` compositions and `rdm verify run`, each of
the last two a local operation the generated command runs.
`phase.update` and `task.update` reach the worktree side of their write
through the read-only `worktree.status` operation, and the gate receives
its observation from them as data; `rdm review source` runs `review.source`,
which moved here from the reviews extension. The extension reads
roadmaps, phases and tasks only through host operations: each item alone
through `phase.get`, `task.get` and `roadmap.get`, so a sibling phase or
a plan whose file does not parse cannot fail the read, and a roadmap's
done-ness and progress through `roadmap.show`. Only the serving
extension's own `not-found` means the item does not exist; any other
failure (the item's own file does not parse, no extension offers the
operation) is reported as it is. `rdm worktree`, `rdm verify run` and
`rdm review source` exist only with the `ext-worktrees` feature (which
needs `git`); `rdm verify resolve`, the projects extension's
`verify.resolve`, only with `ext-projects`.

Tasks followed (`extract-roadmaps-and-tasks` phase 1): `rdm task` is
generated from `rdm_ext_tasks`' operations and exists only with the
`ext-tasks` feature (`rdm promote` moved to the roadmaps extension,
below), and the web extension's task pages call its operations. Every other extension reads tasks only through the host, by
the helper the worktrees extension introduced, now
`rdm_extkit::items::PlanItems`: `task.get` for one task (review targets,
a plan's `implements`, a run's target), `task.records` for every task
(the needs-review queue, search, the backlog report), `task.list` for the
tree's leaves, and `task.stamp-review` for `rdm review restamp`'s write.
An `rdm` command hands those functions its store joined to a host
(`items::Hosted`): each call is a top-level call over the same store that
never commits or discards it, so the caller's staged writes stay its
own. With no extension offering the task operations, search, the backlog
report and the tree list no tasks, and every other task read fails with
`host.unknown-operation`.

Roadmaps and phases followed (`extract-roadmaps-and-tasks` phase 2): `rdm
roadmap`, `rdm phase`, `rdm list`, `rdm next`, `rdm tree` and `rdm
promote` are generated from `rdm_ext_roadmaps`' operations and exist only
with the `ext-roadmaps` feature, and the web extension's roadmap and phase
pages call its operations. `rdm promote` is the roadmaps
extension's `roadmap.promote`, which reads the task through `task.get` and
writes it through `task.fold-into`. `rdm describe` is the projects
extension's `describe.show`, and exists only with the `ext-projects`
feature. Every other extension reads roadmaps and phases
only through the host, by the same `PlanItems` helper: `roadmap.get` and
`phase.get` for one item (review targets, a plan's `implements`, a run's
target), `roadmap.records` for every roadmap with its phases (the
needs-review and blocked queues, search, the backlog report), and
`phase.stamp-review` for `rdm review restamp`'s write. With no extension
offering the roadmap operations, search and the backlog report list no
roadmaps or phases, and every other roadmap or phase read fails with
`host.unknown-operation`.

The project pages followed (`split-server-and-ui` phase 2). `rdm-ext-web`
holds every page and resource `rdm serve` answers under `/` and
`/projects`, its forms, templates, scripts and stylesheet: 34 routes, each
answered by an operation of its own (`web.tasks`, `web.task-update`), and
five assets. One more operation, `web.layout`, puts another extension's page in
their layout and has no route. It reads and writes plan data through the other extensions'
operations only. A part of a page whose extension is missing — the reviews on
a task's page — is left out, and a page whose own extension is missing is
`404`. It is written to be mounted at `/`, where `rdm serve` mounts it, and
renders with `rdm-html`, the library it shares with the server's own pages.
Its operations have no command; `rdm op call` can run one with a
`RouteRequest` as input. `[server] quick_filters` is its configuration, read
from `rdm.toml` for each request unless `rdm serve` was given others.

## First-party operations

Every first-party command family is registered as operations. The
inventory below is the denominator: each in-scope command has an operation
whose output equals its `--format json` output (`op_parity`'s read rows),
and each mutating command has one that stages the same changes (its write
rows, run on two copies of one seeded repo).

- **Generated commands.** `rdm task …`, `rdm roadmap …`, `rdm phase …`,
  `rdm plan …`, `rdm review …`, `rdm link …`, `rdm backlinks`, `rdm
  migrate links`, `rdm search`, `rdm tag list`, `rdm backlog report`,
  `rdm list`, `rdm next`, `rdm tree`, `rdm promote`, `rdm describe`,
  `rdm run …`, `rdm cost`, `rdm cost report`, `rdm model …`, `rdm
  project …`, `rdm config …`, `rdm worktree …`, `rdm verify …`, `rdm
  guidance …`, `rdm citation …`, `rdm tour`, `rdm status`, `rdm commit`,
  `rdm discard`, `rdm conflicts`, `rdm resolve`, `rdm session …` and `rdm remote …` are generated from their operations
  (the last seven from the host's own [host
  operations](#host-operations)) (see
  [The generated CLI](#the-generated-cli)): their adapter hints state the
  command's interface, and their views its text and markdown output, so for
  those commands the operation is the command. The roadmap group's other
  operations — `roadmap.get`, `roadmap.records`, `roadmap.overview` (`rdm
  list`) and `roadmap.promote` (`rdm promote`) — are no `rdm roadmap`
  command, the phase group's — `phase.get`, `phase.next` (`rdm next`)
  and `phase.stamp-review` — no `rdm phase` command,
  `plan.apply-verdict`, which the reviews extension calls, no `rdm plan`
  command, and `review.annotations` and `review.records`, which other
  extensions call, no `rdm review` command. The `review` group spans two
  extensions: `rdm review source` is the worktrees extension's
  `review.source`, every other `rdm review` command the reviews
  extension's, and so does the `verify` group: `rdm verify resolve` is the
  projects extension's `verify.resolve`, `rdm verify run` the worktrees
  extension's `verify.run`. `link.check`'s output carries `broken`, which its
  `fails_when` hint makes the command's exit 1. `model.agents` and
  `model.step`, which other extensions call, are no `rdm model` command.
  The five `worktree.*` command operations and `verify.run` are local
  operations: they create, list and remove code-repo checkouts and
  branches, or spawn the verification command, in the directory the
  command was run in; `verify.run`'s `status` is its exit status (its
  `exits_with` hint). `agent-config.emit` is a local operation too: it
  writes the instruction guide, skill files, plugin tree, model-specific
  agent definitions or starter guidance documents into a consumer's repo or
  the user's config directory, and its command hint asks for the command
  reference the guide ends with (`adapter.commands`). The four `agent.*`
  operations are local as well: they open, find and end programs on the
  machine the command was run on. `config set --global`
  is `config.set` with `global`, a local operation: it writes the user's
  global config file, outside the plan repo and the changeset, and refuses
  a repo-only key.
- **Inputs** are the command's flags in snake_case, the CLI's string
  values, clap's defaults, `additionalProperties: false`. Conflicts the
  schema cannot express, and the command's own refusals, are checked in the
  operation and refused as `invalid-input` before anything is staged.
  Adapter-only flags (`--no-edit`, `--format`, `--numbered`, `--no-index`)
  have no input.
- **Adapter defaults stay with the adapter.** `project` is a required input
  wherever the command resolves `--project`; `RDM_PROJECT`/`default_project`
  resolution is a hint. So are `run record`'s and `cost`'s
  `CLAUDE_CODE_SESSION_ID` fallbacks, and the review author (the input, else
  the context's actor). Configuration *resolution* is not an adapter
  default: operations read `rdm.toml` through the store, the global config
  through the CLI's own reader, and the documented `RDM_*` overrides from
  the process environment, exactly as core's resolvers do.
- **Outputs.** A command that prints only a line of text has an operation
  returning what it wrote: the document's JSON, or `{deleted}`,
  `{archived}`, `{unarchived}`, `{removed}`; `task.update` returns
  `{task}` and `phase.update` returns `{phase}`, each recording its
  needs-review warning through `Host::warn`. Error text is not held to
  parity.
- **Top-level verbs** with no CLI group: `rdm cost` → `cost.session`,
  generated as the `cost` group's own command (`rdm cost report` is
  `cost.report`). `rdm backlinks` is `link.backlinks`, `rdm search` `search.query`, `rdm
  list` `roadmap.overview`, `rdm next` `phase.next`, `rdm tree`
  `tree.show`, `rdm promote` `roadmap.promote`, `rdm tour` `tour.show`,
  `rdm agent-config` `agent-config.emit`, `rdm describe`
  `describe.show`, and `rdm status`, `rdm commit`, `rdm discard`, `rdm
  conflicts` and `rdm resolve` the host's `repo.status`, `repo.commit`,
  `repo.discard`, `repo.conflicts` and `repo.resolve`, each generated at
  that path by its command hint.
  `search.query` hints no project, since `rdm search --project` is a
  filter no default fills in; `roadmap.overview` does not require one,
  so `rdm list --all` runs with none resolvable; `describe.show` and the
  `agent.*` operations hint no project and run without a plan repo.

### In scope (114)

| Command | Class | Operation | Crate |
|---|---|---|---|
| roadmap create | mutating (+json), body from input | `roadmap.create` | roadmaps |
| roadmap show | JSON read | `roadmap.show` | roadmaps |
| roadmap update | mutating | `roadmap.update` | roadmaps |
| roadmap list | JSON read | `roadmap.list` | roadmaps |
| roadmap depend | mutating | `roadmap.depend` | roadmaps |
| roadmap undepend | mutating | `roadmap.undepend` | roadmaps |
| roadmap deps | read | `roadmap.deps` | roadmaps |
| roadmap delete | mutating | `roadmap.delete` | roadmaps |
| roadmap split | mutating | `roadmap.split` | roadmaps |
| roadmap archive | mutating | `roadmap.archive` | roadmaps |
| roadmap unarchive | mutating | `roadmap.unarchive` | roadmaps |
| list | JSON read | `roadmap.overview` | roadmaps |
| next | JSON read | `phase.next` | roadmaps |
| tree | JSON read | `tree.show` | roadmaps |
| phase create | mutating (+json), body from input | `phase.create` | roadmaps |
| phase list | JSON read | `phase.list` | roadmaps |
| phase show | JSON read | `phase.show` | roadmaps |
| phase history | JSON read | `phase.history` | roadmaps |
| phase update | mutating, workspace | `phase.update` | roadmaps |
| phase remove | mutating | `phase.remove` | roadmaps |
| phase renumber | mutating | `phase.renumber` | roadmaps |
| phase split | mutating, body from input | `phase.split` | roadmaps |
| task create | mutating (+json), body from input | `task.create` (phase 1) | tasks |
| task show | JSON read | `task.show` (phase 1) | tasks |
| task history | JSON read | `task.history` (phase 1) | tasks |
| task list | JSON read | `task.list` (phase 1) | tasks |
| task update | mutating, workspace | `task.update` | tasks |
| task merge | mutating | `task.merge` | tasks |
| promote | mutating, body from input (`--into`) | `roadmap.promote` | roadmaps |
| plan create | mutating (+json), body from input | `plan.create` | plans |
| plan show | JSON read | `plan.show` | plans |
| plan list | JSON read | `plan.list` | plans |
| plan update | mutating | `plan.update` | plans |
| plan delete | mutating | `plan.delete` | plans |
| review source | JSON read, workspace | `review.source` | worktrees |
| review pending | JSON read, workspace | `review.pending` | reviews |
| review restamp | mutating (+json), workspace | `review.restamp` | reviews |
| review blocked | JSON read | `review.blocked` | reviews |
| review start | mutating (+json), body from input; workspace for `change/` | `review.start` | reviews |
| review comment | mutating (+json), body from input; source for `change/` | `review.comment` | reviews |
| review submit | mutating, body from input | `review.submit` | reviews |
| review list | JSON read | `review.list` | reviews |
| review requests | JSON read | `review.requests` | reviews |
| review settled | JSON read | `review.settled` | reviews |
| review gating | JSON read | `review.gating` | reviews |
| review show | JSON read | `review.show` | reviews |
| review update | mutating (+json); workspace for `--applied-commit` | `review.update` | reviews |
| review delete | mutating | `review.delete` | reviews |
| run record | mutating (+json) | `run.record` | runs |
| run unit-start | mutating (+json) | `run.unit-start` | runs |
| run unit-end | mutating (+json) | `run.unit-end` | runs |
| run round | mutating (+json) | `run.round` | runs |
| run close | mutating (+json) | `run.close` | runs |
| run list | JSON read | `run.list` | runs |
| run show | JSON read | `run.show` | runs |
| cost | JSON read (transcripts) | `cost.session` | runs |
| cost report | JSON read | `cost.report` | runs |
| search | JSON read | `search.query` | search |
| backlog report | JSON read | `backlog.report` | search |
| tag list | JSON read | `tag.list` | search |
| link check | JSON read; source for code links | `link.check` | links |
| link list | JSON read | `link.list` | links |
| link resolve | JSON read | `link.resolve` | links |
| backlinks | JSON read; source for `src` targets | `link.backlinks` | links |
| migrate links | mutating (+json) | `migrate.links` | links |
| project create | mutating | `project.create` | projects |
| project show | JSON read | `project.show` | projects |
| project update | mutating (+json) | `project.update` | projects |
| project list | JSON read | `project.list` | projects |
| config get | text read (named by the phase body: "config queries") | `config.get` | projects |
| config list | text read (same) | `config.list` | projects |
| config set | mutating (repo and `--project` scope); with `--global`, a local operation writing the global config | `config.set` | projects |
| model resolve | JSON read | `model.resolve` | models |
| model show | JSON read | `model.show` | models |
| verify resolve | JSON read | `verify.resolve` | projects |
| verify run | local: spawns the configured command; exit status from its output | `verify.run` | worktrees |
| worktree add | local: creates or reuses a code-repo checkout | `worktree.add` | worktrees |
| worktree list | local read | `worktree.list` | worktrees |
| worktree current | local read | `worktree.current` | worktrees |
| worktree remove | local: removes a checkout and its branch | `worktree.remove` | worktrees |
| worktree prune | local: removes done items' checkouts | `worktree.prune` | worktrees |
| worktree throwaway | local: creates or resets a disposable checkout of one commit | `worktree.throwaway` | worktrees |
| worktree throwaway-remove | local: removes a disposable checkout | `worktree.throwaway-remove` | worktrees |
| guidance list | JSON read; source | `guidance.list` | guidance |
| guidance show | JSON read; source | `guidance.show` | guidance |
| citation to | JSON read; source | `citation.to` | citations |
| citation from | JSON read; source | `citation.from` | citations |
| citation list | JSON read; source | `citation.list` | citations |
| tour | JSON read; source, with `--on` the item's worktree | `tour.show` | citations |
| describe | JSON read | `describe.show` | projects |
| agent-config | local: writes the guide, skills, plugin tree, agents or starter guidance into a consumer's repo; needs no plan repo | `agent-config.emit` | agent-config |
| agent launch | local: starts an agent in a tmux window, in the background or in the user's editor; needs no plan repo | `agent.launch` | agents |
| agent list | local read; needs no plan repo | `agent.list` | agents |
| agent focus | local: selects a session's window, asks the user's editor to show it, or says how to attach to it; needs no plan repo | `agent.focus` | agents |
| agent stop | local: ends a session; needs no plan repo | `agent.stop` | agents |
| agent register | local: records a session that the user's editor started; needs no plan repo | `agent.register` | agents |
| agent unregister | local: removes the record of a session in the user's editor; needs no plan repo | `agent.unregister` | agents |
| status | JSON read (bare) | `repo.status` | rdm-host |
| commit | git commit (bare JSON) | `repo.commit` | rdm-host |
| discard | git discard (bare JSON) | `repo.discard` | rdm-host |
| conflicts | read | `repo.conflicts` | rdm-host |
| resolve | git merge | `repo.resolve` | rdm-host |
| session id | JSON read (bare) | `session.id` | rdm-host |
| session journal | JSON read (bare) | `session.journal` | rdm-host |
| session list | read | `session.list` | rdm-host |
| session adopt | session state | `session.adopt` | rdm-host |
| session discard | session state | `session.discard` | rdm-host |
| session gc | session state | `session.gc` | rdm-host |
| remote add | git remote | `remote.add` | rdm-host |
| remote remove | git remote | `remote.remove` | rdm-host |
| remote list | read | `remote.list` | rdm-host |
| remote fetch | git remote | `remote.fetch` | rdm-host |
| remote push | git remote | `remote.push` | rdm-host |
| remote pull | git merge | `remote.pull` | rdm-host |

Two operations of the `models` extension have no command: other
extensions and adapters call them. `model.agents` lists the model-specific
agents the `[models]` policy dispatches through on the Claude host (what
`rdm agent-config claude --skills`/`--agents` render), and `model.step`
checks a dispatch step name and returns its canonical form (what
`run.round` calls). Both are listed on the guide's `rdm op call` line.
Likewise the `gates` extension's `gate.check`, which `phase.update` and
`task.update` call to decide the `reviewed` gate, and the `worktrees`
extension's `worktree.status`, which they call for the worktree side of
their write (input `{project, item, source?, start_commit?,
started_head?, observe?}`; output `{source?: {head, branch}, start_commit?,
observed?}`). And the `reviews` extension's `review.annotations`, which
`link.backlinks` calls for the review comments anchored on a commit or a
source path (input `{project, query}`, `query` being `{"commit": "<sha>"}`
or `{"path": "<path>", "pinned"?: "<sha>"}`; output `{parts: [{document,
part, target}]}`). And the item reads the worktrees extension makes:
the `roadmaps` extension's `roadmap.get` (input `{project, slug}`; the
roadmap as `roadmap.show` returns it without `phases`, `total_phases`,
`done_phases` and `progress`, reading only `roadmap.md`) and `phase.get`
(input `{project, roadmap, stem}`, `stem` a stem or a number; the phase
as `phase.show` returns it — naming its `project`, as every phase's JSON
does — without `prev_phase`, `next_phase`, `plans` and
`estimate_snapshot`), and the `tasks` extension's `task.get` (input `{project,
slug}`; the task without `plans`, with its `review_sha` and
`review_branch` when set). Each reads the one document — a phase
number is resolved against its roadmap's phases — so a document elsewhere
that does not parse cannot fail it, and a missing item is the
extension's `<ns>.<kind>-not-found` (class `not-found`). Two more `tasks`
operations have no command, for the extensions that read every task or
stamp one: `task.records` (read-only; input `{project}`; every task of
the project as `task.get` returns it, with its body, sorted by slug —
what the needs-review queue, search and the backlog report read) and
`task.stamp-review` (mutating; input `{project, slug, sha, branch?}`;
sets the task `needs-review` stamped with that SHA and branch and
returns it as `task.get` does — what `rdm review restamp` writes). The
tree reads its task leaves through `task.list` (`status: all`, or
`active`). Their `roadmaps` counterparts: `roadmap.records` (read-only;
input `{project, lenient?}`; every roadmap of the project in list order,
each with its computed `status` and its phases as recorded, bodies and
review stamps included — what the needs-review and blocked queues,
search and the backlog report read; `lenient` skips a roadmap or phase
file that does not parse instead of failing) and `phase.stamp-review`
(mutating; input `{project, roadmap, stem, sha, branch?}`; sets the
phase `needs-review` stamped with that SHA and branch — what `rdm review
restamp` writes). And `task.fold-into` (mutating; input `{project, slug,
roadmap, stem}`): marks the task done, its body ending with a pointer to
the phase it was consolidated into, and returns it as `task.get` does —
what `roadmap.promote` writes to the task once it has created the phase.
And the `reviews` extension's `review.records` (read-only; input
`{project, no_body?}`): every review of the project as its document
records it, sorted by id, with no anchor resolved — `{id, author, target,
state, verdict?, submitted?, implements?, follows?, gating?, rechecked?,
body, comments}`, `target` in the stored mapping, `implements` as a tagged
`{kind, …}` mapping, `gating` the ids of the comments marked so, `rechecked`
the stored links and `comments` the comment bodies in order; `no_body` leaves
`body` and `comments` empty, and nothing else. It is what the reviewed gate, `plan
show` and search read reviews through. And the `plans` extension's
`plan.apply-verdict` (mutating; input `{project, slug, verdict}`, `verdict`
one of `approve`, `request-changes`, `comment`): sets the plan's status
from the verdict of a review submitted on it — `approve` approves it,
`request-changes` requests changes, `comment` writes nothing, and a
`superseded` plan is never changed — and returns the plan as `plan.update`
does; a plan that does not exist is `plans.plan-not-found` (class
`not-found`). It is what `review.submit` and `rdm review submit` call on an
`approve` or `request-changes` plan review, in the same changeset as the
review; a `comment` one never calls it, and with no extension offering
it the review lands alone. And the `citations` extension's `tour.page`
(read-only; input a `RouteRequest`), which answers the route of the
[tour page](tours.md#the-page) with the document `tour.show` returns or a
page of it.

### Excluded (8)

The common reason: these commands run before the host exists or outside it — provisioning a plan repo before any store exists, the adapter's own process and git hook files, and the entry point itself. They are the CLI's own commands: see [The CLI's own commands](#the-clis-own-commands). Code-repo checkouts, child processes and files outside the plan repo are no longer reasons on their own: a local operation acts on the adapter's machine (see [Workspace ports](#workspace-ports)).

| Command(s) | Reason |
|---|---|
| hook uninstall | Git hook files. |
| init, bootstrap, bootstrap doctor | Provisioning before a store exists (carve-out (a) of [`PRINCIPLE-1`](standards/layering.md#principle-1--core-is-the-source-of-truth)). |
| serve | Process lifecycle. |
| info | Reports how the adapter process resolved itself: root discovery, default format, binary path and version. That happens before and outside any call. |
| op list, op call | The entry point itself. |

Variants excluded inside in-scope commands:

- `--numbered` show bodies: a text rendering refused under JSON; the operation's `body` is the data.
- `--format table|markdown`: renderings.

## Executable extensions

An executable extension is a program the host runs as a child process,
speaking newline-delimited JSON-RPC 2.0 over its stdin and stdout. The
contract a third party builds against — every message, its schema, the
protocol version, the error codes, nesting and deadlines — is
[`extension-protocol.md`](extension-protocol.md).

An adapter registers one through the builder, like a built-in:

```rust
use rdm_host::{ExecutableExtension, ExtensionHost, ManifestCache};

let host = ExtensionHost::builder(&kinds)
    .extension(Box::new(
        ExecutableExtension::new("/usr/local/bin/rdm-ext-acme")
            .with_cache(ManifestCache::new(cache_dir)),
    ))
    .build();
```

- **One trait, two transports.** `ExecutableExtension` implements
  `Extension`, so registration, dispatch, changesets and event delivery are
  the ones described above. The child side, `rdm_host::protocol::serve`,
  runs any `Extension` over stdin and stdout, so a Rust extension is
  written once and runs either way.
- **Host methods over the same pipe.** While the host waits on an `op/call`
  or `event`, the child sends `host/*` requests — one per `Host` method —
  and the host answers each inline through the call's `Host`, so the
  child's writes join the one changeset and its nested calls follow the
  same re-entry and poison rules.
- **Lazy start.** The child starts on the first operation or event
  delivered to it, or at registration when its manifest is not cached, and
  lives for the host's life — under the CLI, one command. `ManifestCache`
  keeps each executable's manifest in a directory the adapter chooses, keyed
  by its canonical path, size and modification time, so with a cached
  manifest a command that involves none of its operations or events never
  starts it, and a broken extension still lists. Reading a manifest at
  registration is bounded by `ExecutableExtension::startup_deadline` (10 s
  by default).
- **Deadlines and faults.** A child that misses a request's deadline is
  killed and reaped; one that exits or breaks the protocol is a crash. Both
  are transport faults: see
  [Deadlines and transport faults](#deadlines-and-transport-faults).
- **Shutdown.** Dropping the host closes each child's stdin and kills it
  after a one-second grace.
- **In `rdm`, only by trust.** `rdm` registers an executable extension only
  when the user has trusted it by path: see [Trust](#trust).

### Executable extensions under a server

A server builds a host per request, but an executable's process must
outlive each one. `SharedExecutable` wraps one `ExecutableExtension` for
the adapter's life and hands each host a handle to it
(`SharedExecutable::handle`, registered with `named_extension`), so every
request's host speaks to the same child:

- **One process, one call at a time.** The handles take turns with the
  child: a call has it for its whole exchange, `host/*` requests included,
  and further calls to the same executable wait, first come first served.
  Calls to different executables, and calls to built-ins, never wait
  on it. Operator decision, 2026-12-21: a lock per process, not multiplexed
  calls, which the protocol does not offer.
- **A wait ends at the deadline of the call that waits** — `call_deadline`
  for an operation, `event_deadline` for an event, a render's or a view's
  own; for a manifest not read yet, the startup deadline. The call is then
  refused with `host.extension-busy`, class `refused` (HTTP `409`): nothing
  was sent to the child, which goes on with the call it is on, and the
  request's host can still use the extension. A subscriber refused its turn
  fails with it (`SubscriberFailure::Failed`), which refuses the write for
  `pre-write` and `validate` and is a report for `post-*`. This is not a
  child over its own deadline, which is stopped: `DeadlineExceeded`, class
  `internal`, HTTP `500`. A slot of a page waits for at most half the time it
  has left, and is then a fragment that failed as `Busy`.
- **Two requests cannot wait for each other.** When one request, in the
  middle of a call to extension A, calls B, while another, in the middle of a
  call to B, calls A, neither could go on. The call that would close such a
  ring — of two requests or more — is refused with `host.extension-busy` at
  once, without waiting for its deadline, and the other requests go on.
- **Locks are taken in one order.** A request's turns come first; a flush, a
  commit or a discard then takes the plan repo's locks
  ([`PRINCIPLE-3`](standards/layering.md#principle-3--io-lives-behind-the-store-trait)) and has
  given them back before the next extension is called. No request waits for a
  turn while it holds one of those.
- **Lazy start, shared manifest.** The first successful read of the
  manifest, from the cache when it holds one, is kept, and every later
  host's registration reuses it, so building a host per request starts
  nothing; with a cached manifest the child starts on the first call
  delivered to it. A read that fails (the executable missing, slow past the
  startup deadline, crashing in `initialize`) is not kept: that request's
  host refuses the extension, and the next request's host reads again.
- **A replaced executable.** When a child started after a fault describes
  itself differently from the kept manifest, that call fails as a crash and
  the kept manifest is dropped, so the next request's host registers the
  executable's new manifest — no server restart needed.
- **Restart after a fault.** A fault (a missed deadline, a crash, a broken
  protocol) is recorded per host, as for any extension: that host's later
  calls report it. The wrapped `ExecutableExtension` reaps the dead child,
  and the next host's first call starts another.
- **Limits.** One slow call blocks every other call to the same
  executable until it ends or their own deadlines pass; within one call,
  nesting runs over the same pipe as ever. Serving requests concurrently inside one
  process is left to a later protocol version.

`rdm serve` wraps each trusted executable once, at startup, with the
same manifest cache the CLI uses.

## Trust

**An enabled executable extension runs with your authority.** It runs as
you, with your environment, your working directory, and every file and
credential you can reach, unsandboxed — rdm does not confine it. Trust one
the way you would install any program you run. Whoever can replace the file
at a trusted path can run code as you on the next rdm command; under
`rdm serve`, "you" is whoever runs the server.

That is why only you can make one runnable:

- **Trusted by path, in your global config.** `rdm` registers an executable
  extension only from a trust entry in the global config
  (`$XDG_CONFIG_HOME/rdm/config.toml`, else `~/.config/rdm/config.toml`):

  ```toml
  [extensions.trusted.acme]
  path = "/opt/acme/bin/rdm-ext-acme"
  ```

  `rdm ext trust acme --path <executable>` writes it (or write it by hand).
  The path must be absolute: a relative one would be looked up on `PATH`,
  so a config holding one is refused as malformed — rdm warns and trusts
  nothing from it — and `rdm ext trust` makes a relative `--path` absolute
  against the working directory, refusing it unless a file is there.
  Trusting starts nothing.
- **No discovery.** An `rdm-ext-*` program on `PATH` is never picked up, and
  a plan repo can never make one run: `rdm.toml` may require an extension
  by name and version range, but cannot name a path or a command.
- **Pinned to the path, not the file.** The path is recorded as given —
  symlinks are not resolved — and whatever executable is at it when rdm runs
  is the extension. A package manager that replaces the file, or re-points a
  symlink, at that path needs no re-trust; the file's permissions are the
  boundary. The manifest cache notices the replacement (it keys on the
  canonical path, size and modification time) and reads the new manifest.
- **Bound to its name.** A trusted executable is registered under the name
  it is trusted as (`named_extension`): one whose manifest gives another
  name is refused as `NameMismatch`, and one whose manifest cannot be read
  is refused under its name.
- **Registration order.** The `kernel` extension, then the built-ins this
  build compiled in, then the trusted executables in name order. A trusted
  executable named like a built-in is refused as `DuplicateExtension`
  without being started, and one declaring an operation a built-in offers
  is refused as `OperationConflict` (an operation name belongs to the first
  extension given), so a built-in always wins — by extension name and by
  operation name alike, whatever the executable is called.
- **Manifest cache.** `rdm` keeps executable extensions' manifests in
  `$XDG_CACHE_HOME/rdm/extensions`, else `~/.cache/rdm/extensions` (no cache
  when neither is set). It is per machine, shared by every plan repo, never
  committed, and safe to delete.

**What it shows in the web pages is trusted too.** The HTML an extension fills
a [slot](#slots) with, and that of its [own pages](#extension-pages), goes into
the page as it is. rdm does not sanitise it: the extension already runs code
as the server's user. Its scripts run in the browser with the authority of the
page: they can read and change every plan item `rdm serve` serves. But the
clients of `rdm serve` are not trusted, nor is what they wrote: a task's title
or a query parameter can hold markup. So the extension must escape every value
it did not write itself — titles, bodies, ids, what a request holds — before
it puts it in HTML.

Every command that builds the extension host registers the trusted
executables: `rdm op list` and `rdm op call` reach their operations,
`rdm commit` delivers `post-commit` to their subscribers, every built-in
command that writes offers its write to them, and their
[generated commands](#the-generated-cli) — and `rdm --help`, which lists
them — build it too. One of the CLI's own commands (`rdm info`, `rdm hook
uninstall` and the rest) never builds it: it reads no manifest and starts
no extension.

### `rdm ext`

| Command | What it does |
|---|---|
| `rdm ext list` | Lists each trusted extension with its path, and each extension the plan repo requires with its range (`not trusted` when it is not). Starts nothing. `--format json`: `{"extensions": [{"name", "path", "required"}]}`, `path` and `required` `null` when absent. |
| `rdm ext trust <name> --path <executable>` | Records the executable's absolute path, as given, as `[extensions.trusted.<name>]`, replacing any earlier path, and reminds you that it runs with your authority. Warns on stderr, and still records it, when `<name>` is a built-in's: the built-in wins, so the executable is not started. |
| `rdm ext untrust <name>` | Removes the trust entry. |
| `rdm ext doctor` | Starts every trusted extension with no manifest cache, so a cached manifest cannot hide a broken one, and reports each one's manifest (version, api range, operations) or why it was refused, and each of its operations that is not a [generated command](#the-generated-cli) — on its own line, `<op> is not a command: <why> — call it with rdm op call <op> --input '…'`; then, in a plan repo, each required extension's state. Exits 1 if any trusted extension failed or any requirement is unmet; a skipped operation is no failure. `--format json`: `{"extensions": [{"name", "path", "ok", "manifest" + "commands": [{"op", "command"}] + "skipped": [{"op", "message"}] \| "refusal" + "message"}], "required": [{"name", "range", "ok", "message"?}]}`. |

`rdm ext trust` and `rdm ext untrust` read the global config strictly and
refuse to rewrite one that is malformed, rather than replace your other
settings with defaults.

### Required extensions

A plan repo can say which extensions working on it needs, by name and
semantic version range, in its `rdm.toml` — and nothing else under
`[extensions]`:

```toml
[extensions.required]
acme = "^1.2"
```

A repo that enables the `reviewed` gate (`gates.reviewed` resolving `true`
for the repo or any project, under the env overrides — or an invalid
override value) **implies** `gates = "*"`, merged under any declared range,
which wins. A build without the `gates` extension therefore refuses such a
repo, and the refusal says the requirement comes from `gates.reviewed`; `rdm
ext list` and `rdm ext doctor` list it. See
[`docs/core-enforced-gates.md`](core-enforced-gates.md) § "Fail closed: the
implied `gates` requirement".

A requirement is met when an extension of that name is registered at a
version in the range: a built-in this build compiled in, or an executable
trusted on this machine (`ExtensionHost::unmet_requirements`). While one is
unmet, **every command on the repo refuses, reads included** — an extension
the repo relies on to validate or enrich its documents would otherwise be
silently skipped. The refusal lists each unmet extension with its range and
why — not trusted on this machine; trusted at a path but not registered
(missing there, failing to start, naming itself something else) and why; or
trusted at another version; or, when a built-in holds the name, the
built-in's version (or why it was not registered), whatever is trusted as
it — then one `rdm ext trust <name> --path <executable>` line for each a
trusted executable could meet (none for a built-in's, which no trusted
executable can take), and says that `rdm ext doctor` checks them.

Exempt are `rdm ext …` (how a requirement is met), `--help`, `--version` and
`help` (answered before any check). Bare `rdm cost` needs no plan repo, but
as a generated command it opens the root it resolves, so it is refused
there too. `rdm ext` is still refused by a repo too new for this rdm
(`min_rdm_version`): such a repo may give `[extensions]` a meaning this rdm
does not know.

`rdm.toml` can never make an executable run. Any other key under
`[extensions]` (`[extensions.trusted]`, say), or a requirement that is not a
version range string (`acme = { path = "…" }`), is refused with an error
saying the path belongs in your own config via `rdm ext trust`; a malformed
`[extensions]` table refuses every command but `rdm ext`, as an unmet
requirement does, rather than being skipped. A repo that requires nothing
(declared or implied) takes none of this path: no extension host is built.

The check starts a trusted executable only when its manifest is not cached.
A [generated command](#the-generated-cli) that runs on the full host, trusted
executables included, is checked against that host: an executable's command,
and a built-in one of the first two rows below. A required extension that
could not be registered there therefore refuses the command, even if another
start of it would succeed. Every other command builds a host for the check
alone and drops it before it runs, as does a built-in command when no
executable is trusted.

**Which host a command runs on.** One of the
[CLI's own commands](#the-clis-own-commands) builds none, but for `rdm op`,
`rdm serve` and `rdm ext doctor`, which build the full host. A generated
built-in command runs on:

| Command | Host |
|---|---|
| One that writes (its operation declares `mutates`): `rdm task update`, `rdm phase create`, `rdm promote`, `rdm plan …`, `rdm review submit`, `rdm run record`, `rdm migrate links` and the rest | The full host, trusted executables included, as `rdm op call` does. |
| A [host operation](#host-operations): `rdm commit`, `rdm status` and the rest | The full host. |
| One that only shows a document's [contributed fields](#contributed-fields): `rdm task show`, `rdm phase show`, … | The built-in host with the fields each trusted executable contributes, read from its manifest. Nothing else of it is used, and its whole manifest is judged as the full host judges it (`ExtensionHostBuilder::fields_of`), so one refused there adds no field here. |
| Any other: `rdm task list`, `rdm search`, … | The built-in host alone. |

A trusted executable's `pre-write`, `validate` and `post-write` subscribers
therefore see a write made by a built-in command as they see the same write
made through `rdm op call`: a refusal stops the command and nothing reaches
disk, and a failed `post-write` is a warning. In the first three rows an
executable starts when its manifest is not cached; with the manifest cached,
only when an event it subscribes to is delivered, so a read starts none.

**An executable that cannot be used.** One that is registered but then
crashes, breaks the protocol or misses its deadline refuses the write
([How a subscriber fails](#how-a-subscriber-fails)). One that could not be
registered — missing at its path, its manifest unreadable or refused — does
not stop the write: without a manifest rdm cannot tell what it subscribes to,
and one broken trust entry would block writes in every plan repo on the
machine. A built-in command that writes goes ahead and warns on stderr:
``warning: trusted extension `acme` does not see this write: <why>``.
A plan repo that relies on a subscriber's check lists the extension under
`[extensions.required]`: then every command but `rdm ext` is refused while it
is not registered, so no built-in command writes past it.

**What a subscriber does not see**, even then:

| Change | Why |
|---|---|
| `rdm discard`, `rdm session discard` | Host operations: they restore files in the repository directly and raise no `pre-write` or `validate`. |
| `rdm resolve`, `rdm remote pull` | Host operations: a merge or a fast-forward brings in documents written elsewhere. |
| The same host operations through `rdm op call` or `POST /ops/<name>` | They run the same code. |
| `rdm init`, `rdm bootstrap` | They provision the plan repo, or clone it, before a host exists. |
| `rdm project create`, `rdm project update`, `rdm config set`, and the `min_rdm_version` that `rdm migrate links` raises | They run on the full host, but a project and `rdm.toml` are no registered kind's document, so there is no event for them. |
| A file edited by hand, or a `git` command run in the plan repo | rdm is not involved. |

A subscriber that itself runs an `rdm` command that writes raises events of
its own, and is started again to handle them, so it must not do so
unconditionally.

## The `rdm op` entry point

`rdm op list` lists the registered operations (`--format json`: every spec
with its extension, plus `refused`); `rdm op call <name> --input '<json>'`
runs one as a top-level call over the plan repo's store and prints its
output. Its call context's actor is the review author (`RDM_REVIEW_AUTHOR`,
else the OS user), and each `--context <key>=<value>` (repeatable) adds an
entry, the value read as JSON when it parses and as a string otherwise; a
malformed entry or key exits 1 naming it. It attaches the
[workspace](#workspace-ports) `WorkspaceOwner` finds — the source role
for the project the input names, the checkout it runs in. The operation's
warnings are printed on stderr, one `warning: <message>` line each, before
the output; under `--format json` they are not printed there but put in
the document instead: `{"output": <output>, "warnings": [{"code",
"message"}, …]}`, and only when there are any, so a call without warnings
prints its bare output as before (an output may be an array, or carry a
`warnings` key of its own, so they are not merged into it). Both are hidden
from `rdm --help`; a trusted extension's operations are also commands of
their own ([The generated CLI](#the-generated-cli)). `op` and `ext` are
reserved command-group names.

## The CLI's own commands

Every other command is generated from an operation; these few are the
CLI's own, because they run before the host exists or outside it:

| Command | Why it is the CLI's own |
|---|---|
| `rdm init` | Creates the plan repo, so it runs before any store, and so any host, exists. |
| `rdm bootstrap`, `rdm bootstrap doctor` | Provision and check a plan repo's checkout before a store is opened (carve-out (a) of [`PRINCIPLE-1`](standards/layering.md#principle-1--core-is-the-source-of-truth)). |
| `rdm serve` | The server process's lifecycle; its plan-repo operations are served over HTTP as `POST /ops/<name>`. |
| `rdm hook uninstall` | Removes legacy git hook files from a checkout: no plan-repo document is involved. |
| `rdm info` | Reports how the adapter process resolved itself (root discovery, default format, binary path, version) before and outside any call. |
| `rdm ext …` | Trusts and inspects executable extensions: it decides which host is built, so it cannot run inside one. |
| `rdm op list`, `rdm op call` | The entry point to operations itself. |
| `rdm help` | clap's own. |

A build without the `git` feature has no `rdm session …` commands: the
host's plan-repo operations need a git store.

## The generated CLI

A trusted executable extension's operation `<group>.<verb>` runs as
`rdm <group> <verb>`, generated from its spec, and `rdm --help` lists its
group ("Operations of extension `acme`"). The schema-to-command rules are
the host's (`rdm_host::adapter`: `CommandShape`, `Generic`); the CLI only
maps them onto clap.

**Which operations become commands.** Every operation of a trusted
executable extension, and each built-in operation that opts in with a
`command` hint. The tasks extension's six command operations opt in, so
every `rdm task …` command is generated from them, and the roadmaps
extension's eleven `roadmap.*` and eight `phase.*` command operations do, so
every `rdm roadmap …` and `rdm phase …` command is too, as the plans
extension's five `plan.*` command operations make every `rdm plan …`
command, and the reviews extension's eleven `review.*` command operations
with the worktrees extension's `review.source` every `rdm review …`
command (a group may hold several built-in extensions' operations), and
the links extension's five command operations make every `rdm link …`
command, `rdm backlinks` (a top-level verb, by its hint's `path`) and `rdm
migrate links`, and the search extension's three make `rdm search` (a
top-level verb), `rdm tag list` and `rdm backlog report`, as the roadmaps
extension's `roadmap.overview`, `phase.next`, `tree.show` and
`roadmap.promote` make the top-level `rdm list`, `rdm next`, `rdm tree`
and `rdm promote`, and the projects extension's `describe.show` makes
`rdm describe`, and the runs extension's nine operations make every `rdm
run …` command, `rdm cost` (the `cost` group's own command) and `rdm cost
report`, and the models extension's `model.resolve` and `model.show` make
`rdm model resolve` and `rdm model show`, and the projects extension's
`project.*` and `config.*` operations every `rdm project …` and `rdm
config …` command, and the worktrees extension's five `worktree.*` local
operations every `rdm worktree …` command, as its `verify.run` with the
projects extension's `verify.resolve` make `rdm verify run` and `rdm verify
resolve`, and the agent-config extension's `agent-config.emit` makes
the top-level `rdm agent-config`, and the agents extension's
`agent.*` local operations every `rdm agent …` command, and the host's own
17 `repo.*`,
`session.*` and `remote.*` operations make the top-level `rdm status`,
`rdm commit`, `rdm discard`, `rdm conflicts` and `rdm resolve` and every
`rdm session …` and `rdm remote …` command (`rdm commit -m` by a flag's
`short` hint). A built-in's generated command that writes runs on the full
host, so its events reach the trusted executables that subscribe to them, and
so does a host operation, for `repo.commit`'s `post-commit`. One that only
reads runs on the built-in host, with the contributed fields when it shows
them (the table in [Required extensions](#required-extensions)). A built-in
group that is generated takes the place of the derived one, and an executable's
operation in that group is skipped (`first-party group`). A built-in
operation without a `command` hint (the kernel's `doc.*`, the four op-only
task operations, `roadmap.get`, `roadmap.records`, `phase.get`,
`phase.stamp-review`, `plan.apply-verdict`,
`review.annotations`, `review.records`, `review.add-comment`,
`review.edit-comment`, `review.remove-comment`, `review.anchor-selection`,
`review.counts`, `review.on-document`, `link.resolve-text`,
`link.annotations`, `worktree.status`, `model.agents`,
`model.step` and the rest) has
no
generated command: it keeps its derived
command, if it has one, and stays reachable through `rdm op call`.

**Naming and collisions.** An operation's command is `rdm <group> <verb>`
unless its `command` hint places it elsewhere: a one-word `path` is a
top-level verb (`rdm <word>`), and an empty one is no command at all (the
operation stays callable through `rdm op call`, and is not reported as
skipped). A group or top-level verb is not generated, and each of its
operations is skipped, when its name — or one of a top-level verb's aliases
— is one of the CLI's own commands in this build (aliases and hidden
commands, `op` included) or a reserved name (`help`, `ext`, `op`). A verb `help` is skipped
too: clap reserves it. Verbs are never added to a derived group. Operations
of several executables may share a group; their verbs merge (operation
names are unique registry-wide, and an executable can never take a
built-in's — it is refused as `OperationConflict`), and an operation whose
command or alias another operation already holds is skipped. `rdm ext
doctor` lists each skipped operation, with why, and each skipped one stays
callable through `rdm op call`.

**A group's own command.** An operation whose one-word `path` names a
generated group of the same party (built-in, or executable) is that
group's own command: `rdm <group>` with no verb runs it, its flags are the
group's own, and they are refused before a verb (`rdm <group> --flag
<verb>` exits 2). Registration order does not matter — a group created
after a top-level verb of its name adopts it. Its help line is the first
`group_about` of the group's operations, else the own operation's
`summary`, and its `about` is the group's long help. An own operation
that takes a positional is skipped (its value would be read as a verb),
and so is a second one for the same group.

**How a schema and its hints become arguments.**

- Every property under the input schema's `properties` is a parameter, and
  so is every name in `required` it does not declare (untyped). An input
  schema that is not an object schema is not a command.
- **Flags.** A property is `--<property>`, `_` read as `-` (`due_date` is
  `--due-date`), or the spelling its `flags` hint's `long` gives. A property
  that is not `[a-z][a-z0-9-]*` once mapped, two properties that map to one
  flag, and a flag rdm reserves (`--format`, `--no-index`, `--help`, and
  `--body` for any property but the body) make the operation no command. A
  `flags` hint's `value_name` names the value in help (`--since <SHA>`).
- **Positionals.** The hinted `positional` properties, in hint order. An
  optional positional before a required one, or a list positional that is
  not last, makes the operation no command.
- **Env.** An `env` hint is the variable whose value stands in for an
  absent argument, shown in `--help` as `[env: VAR=]`. For a property
  that is one side of a `conflicts` pair the variable yields: it is read
  only when neither the property nor any parameter it conflicts with is
  given, an empty variable counts as unset, and `--help` shows it as
  `[env: VAR]` after the description — so `rdm cost --workflow-run <id>`
  is never refused for the session its variable names.
- **Body.** The hinted `body` property is always `--body <text>`, whatever
  its name; `--body` is authoritative. Where else it comes from is its
  `body_input`: `piped` reads it from piped stdin when `--body` is not given
  (trailing newlines are trimmed, no editor opens), `editor` does too and
  otherwise opens `$VISUAL`/`$EDITOR` at a terminal, adding `--no-edit` to
  suppress that, `flag-or-editor` opens the editor the same way but never
  reads stdin (so a command run with stdin an open pipe never waits on it),
  and `flag` reads it from nowhere else — stdin is never read. With no
  `body_input`, a required body is `piped` and an optional one `flag`. The
  command line never requires a body, and the host's validation does once
  it is resolved. A body a `requires` pair lets be given only together with
  another parameter is read from stdin or an editor only when that
  parameter is given; without it, neither is touched. A body that is also
  positional, and a property spelled
  `--no-edit` beside an `editor` or `flag-or-editor` body, make the
  operation no command.
- **Project.** The `project` hint's property is an optional `--<flag>`;
  when it is not given, rdm resolves it as every command resolves
  `--project`: `RDM_PROJECT`, else the repo's `default_project`, else the
  command fails naming them. When the input schema does not require the
  property, a project that does not resolve is left out instead, for the
  operation to judge.
- **Required.** A property in `required` is a required argument, which its
  env variable may supply; the body and the project are the exceptions
  above, and a property whose schema gives a `default` is not required —
  the default stands in, shown in `--help` as `[default: …]`.
- **Values,** from the property's `type` (`null` removed), `enum` and
  `items`: an optional `boolean` flag with no env hint is a switch (present
  is `true`); any other `boolean` takes `true` or `false`; `integer` and
  `number` are parsed as JSON numbers; `string` is taken as given; an
  `enum` lists its possible values; an `array` of a scalar is a list,
  repeatable and comma-separated as a flag (`--tags a,b`; a `flags` hint's
  `comma_separated: false` keeps `--tag a,b` one value, and its
  `multiple_values` lets one occurrence take several, `--from a b`),
  several arguments as the last positional; anything else is JSON text; a
  property with no `type` is JSON when it parses and text otherwise. A
  `flags` hint's `hyphen_values` lets a flag's value start with `-`
  (`--body "- a list"`, clap's `allow_hyphen_values`) instead of being
  read as another flag.
- **Adapter flags** are rdm's, not the operation's: an `ignored` flag is a
  switch accepted with no effect; a `context` flag takes a value that
  becomes the call-context entry its `key` names (`--override-gate
  <REASON>` is `gate.override`); a `numbered` flag is a switch that prints
  only the output property it names, each line numbered `cat -n` style, and
  is refused with an explicit `--format json` or `--format table`; a
  `value` flag is a switch that prints only the output property it names,
  as given, alone on one line — a string unquoted, anything else as JSON —
  or nothing when it is `null` or absent, and takes precedence over
  `--format`, so it is never refused with one (`config get --raw`). An
  adapter flag that is not a flag name, or that is already a flag of the
  command, makes the operation no command.
- **Conflicts.** Each `conflicts` pair — properties or adapter flags — is
  refused together by the command line (exit 2).
- **Requires and required-unless.** A `requires` pair `[a, b]` is clap's
  `requires` on `a`: `a` without `b` is refused (exit 2). A
  `required_unless` pair `[a, b]` is clap's `required_unless_present` on
  `a`: with neither given, `a` is a missing required argument (exit 2). A
  `requires_one_of` entry `[a, [b, …]]` is a clap group of the others,
  which `a` requires: `a` with none of them is refused (exit 2).
- **Help** is the property's `description`; the verb's is the operation's
  `summary`, with the `command` hint's `about` under it in `--help`, its
  `aliases` listed beside it, and its group's help line the first
  `group_about` of the group's operations (else "Operations of extension
  `…`").

**Invalid input is refused, naming the argument, before anything runs.** A
missing required argument, a value outside an `enum` and an unknown flag
are clap's errors (exit 2). A value that does not convert
(`` --count: `abc` is not an integer ``) and one the input schema refuses
(`ExtensionHost::check_input`; `--count: expected at least 1, found 0`,
with the property named beside the flag when they differ) exit 1 under
`` invalid input for `rdm <group> <verb>` — nothing ran: ``. None of them
opens the plan repo or starts the extension.

**A repo command.** A generated command runs on the plan repo like any
other: refused by a repo too new for this rdm, by unmet required
extensions and without an `rdm.toml`; it runs as one top-level call with
the review author as actor, prints the staged notice for a mutating
operation, and warns of each `post-write` failure, as `rdm op call` does.
A command whose `command` hint sets `without_plan_repo` is the exception to
the `rdm.toml` refusal (a repo too new is still refused): at a root with no
`rdm.toml` its operation is called with no workspace attached over the
root's own store when one opens (a git checkout). At a root whose store does
not open — not a git checkout, with or without an `rdm.toml` — it is
called over the root's files read-only, and an operation that writes there
fails the command (exit 1, `no plan repo at <root>: nothing was written`).

**Exit status.** A command exits 0 when its operation succeeds, 1 when
rdm or the operation refuses it, and 2 for a command-line error. A command
whose `command` hint names a `fails_when` output property prints its
output in the requested format as usual and then exits 1 when the output
has that property `true`; one whose hint names an `exits_with` property
prints its output as usual and then exits with that property's value when
it is nonzero (1 for a value no exit status can carry).

**Output.** `--format json` prints the operation's output, as `rdm op call`
does, in the same `{"output", "warnings"}` envelope when the operation
warned — unless its `command` hint sets `warnings_on_stderr`, when the
output is printed alone and the warnings go on stderr. In every other
format its warnings are printed on stderr first, as
`warning: <message>` lines. The default format resolves as for every
command. For `human` and `markdown`, an operation that sets `view` is
described by its extension and the view rendered as text or markdown, a
hint's next step spelled as the generated command that runs it (`rdm`, the
command's words, the positionals' values, then `--flag value` for every
other property the input gives — a list comma-joined, a true switch bare);
otherwise an operation that declares the format in `renders` is rendered by
its extension, printed as given; any other is described generically (see
[the rendering framework](#describing-output-the-rendering-framework)). For
`table`, an operation that declares `table` in `renders` is rendered by its
extension; one that sets `view` and whose view is a single table prints that
table (its `empty` text when it has no rows); any other prints the generic
table of the output (columns: the output schema's item properties and the
rows' keys, sorted; an object as a `Field`/`Value` table; `(none)` when
empty). A view or rendering the extension fails is warned
about on stderr and replaced by the generic one; the command still
succeeds, since the operation already did.

**When the host is built.** To parse the command line, only when it may name a
generated command — no command, `--help`, `help`, or a command the derived
CLI does not know — and the global config trusts an executable. Then the
host is built from cached manifests, so an executable starts only on a
cache miss, and running one generated command starts only its extension.
One of the CLI's own commands, its help and `--version` never build it. A
built-in's generated command is parsed without it; one that writes builds it
to run, when the global config trusts an executable, and starts only the
executables subscribed to an event it raises.
