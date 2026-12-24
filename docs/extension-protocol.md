# The executable extension protocol

This is the contract an executable extension implements: a program rdm runs
as a child process and talks to over its stdin and stdout. It carries the
same API a built-in extension is written against
([`extension-host.md`](extension-host.md)), one message per method, so an
extension behaves the same on either transport.

A Rust extension need not implement any of this by hand:
`rdm_host::protocol::serve(extension)` runs any `rdm_host::Extension` as the
child side over stdin and stdout. Everything below is what that function
speaks, written down for extensions in other languages.

## Version

**Protocol version: `0.1.15`.** It is the host API version,
`rdm_host::API_VERSION`, and is versioned separately from rdm releases.
`0.1.1` added an operation's `renders` to the manifest and the
[`op/render`](#oprender) method; both are additive, so an extension
declaring `api: "^0.1"` still matches. An extension that declares `renders`
should require `"^0.1.1"`, so that an older host refuses it
(`ApiUnsupported`) rather than never asking it to render.

`0.1.2` adds the optional `warnings` member of an
[`op/call`](#opcall) response. It is additive too: a `0.1.1` child that
sends none works unchanged, and an older host ignores the member. An
extension that must have its warnings shown should require `"^0.1.2"`.

`0.1.3` adds optional link declarations to each kind of the
kind registry the host sends (**Registry** below): a part's `name`, the
`ref_keys` and `commit` roles, and each reference field's `backlinks` and
`link_floor`. Each has a default an older peer's kind decodes to (a part's
`name` defaults to its list field), so the change is additive.

`0.1.4` adds a second alias form to the registry, `numbered-prefix`, with
its `prefix`; a `u32` alias still carries its `field`, which only that form
requires, and is encoded as before. The phase kind declares one on `stem`
(`"prefix": "phase-"`), so a legacy `phase-<n>-<slug>` stem names the bare
`<slug>` phase. A `0.1.3` registry decodes unchanged, but the change is
not additive for a child that decodes `host/kinds` against the `0.1.3`
schema (`form` only `u32`, `field` required): it fails to decode the phase
kind. The version stays within `0.1` because no rdm release has shipped
the protocol, so no released extension decodes a `0.1.3` registry. An
extension that resolves legacy phase stems through the registry should
require `"^0.1.4"`, since an older host sends no `numbered-prefix` alias.

`0.1.5` adds links to one numbered part of a document: an optional
`fragment` on a kind's `parts` in the registry, what a link names a part
with, and a `part` target on an **Edge**. The review kind declares
`"fragment": "c"`, so `rdm:review/<id>#c2` is an edge to the review's second
comment. A `0.1.4` registry decodes unchanged, to parts that are not
linkable, but a child that decodes edges against the `0.1.4` schema
(exactly one of `doc`, `code`, `commit`) fails on such an edge. The version
stays within `0.1` for the reason given above. An extension that reads
links to parts should require `"^0.1.5"`, since an older host sends one as
a `doc` target whose ID holds the `#`.

`0.1.6` adds a kind's declared status values to the registry: an optional
`statuses` list on its `roles`, each entry a stored `value` and the
lifecycle `stage` it stands for (`pending`, `in-progress`, `needs-review`,
`reviewed`, `done`, `blocked` or `wont-fix`). The task and phase kinds
declare theirs. It is additive: a `0.1.5` kind decodes to one that declares
no statuses, and a kind that declares none encodes no `statuses`. An
extension that reads another kind's statuses through the registry should
require `"^0.1.6"`.

`0.1.7` adds the adapter hints that state a whole command interface to an
operation's `hints` in the manifest: `body_input` (`flag`, `piped`,
`editor` or `flag-or-editor`), `project`, `flags` (with a flag's
`hyphen_values` and its one-character `short`), `conflicts`, `requires`, `required_unless`,
`requires_one_of`, `adapter_flags` (with the `value` action), `local`
and `command` (with its `fails_when`,
`without_plan_repo`, `warnings_on_stderr`, `exits_with` and
`command_reference`, which asks the adapter for call-context entry
`adapter.commands`; a one-word `path` that names
a group is the group's own command, and an `env` hint on a property in a
`conflicts` pair yields to its partner)
(see [the host's Operations](extension-host.md#operations)). Each is
optional and absent from the encoding when empty, so the change is
additive: an older host ignores them and generates the command its older
hints describe. It also adds an operation spec's `view` and the
[`op/view`](#opview) method that answers it: the host sends `op/view` only
for an operation that sets `view`, so an older child is never sent one. A
view's `hint` block may carry a `label` (absent, `Next`), and a view may
hold a `quote` block and a `tree` block. An extension that relies on
any of these should require `"^0.1.7"`.

`0.1.8` adds HTTP contributions: the manifest's optional `routes` and
`assets` (see [HTTP routes and assets](extension-host.md#http-routes-and-assets)),
each absent from the encoding when empty. A route is answered by an ordinary
`op/call`, so there is no new method. It also adds the host error
`call-not-served`, which a `host/call` may now answer. It is additive: an
older child declares neither, and an older host ignores both — so an
extension whose routes must be served should require `"^0.1.8"`.

`0.1.9` adds [`host/repo-list`](#the-workspace), which lists the files beneath
a directory of a source repository at a revision. It is additive: an older
child never sends it, and an older host refuses it as an unknown method. An
extension that lists files should require `"^0.1.9"`.

`0.1.10` adds field contributions: the manifest's optional `fields` (see
[Contributed fields](extension-host.md#contributed-fields)), and each
registry kind's optional `contributed`, the fields every registered extension
adds to it, and the method `host/contributed`. Both properties are absent from
the encoding when empty, so the change is
additive, but an older host ignores `fields` — so an extension that declares
any should require `"^0.1.10"`.

`0.1.11` adds UI contributions: the manifest's optional `slots` (see
[Manifest](extension-host.md#manifest)), a route's optional `title`, and
`pages.navigation` in a **RouteRequest**, the titled pages of every extension.
The new method [`host/fragments`](#calls) asks what the extensions put in a
slot of a page, and two **WireError** codes come with it, `write-in-fragment`
and `unknown-slot`. An operation that fills a slot is sent as an ordinary
[`op/call`](#opcall), whose deadline does not move ([Deadlines](#deadlines)).
Each is absent from the encoding when empty, so the change is additive, but an
older host ignores a manifest's — so an extension that declares either should
require `"^0.1.11"`.

`0.1.12` adds [`host/last-changes`](#documents), which gives the last commit
that changed each of several documents and whether each has uncommitted
changes. It is additive: an older child never sends it, and an older host
refuses it as an unknown method. An extension that asks should require
`"^0.1.12"`.

`0.1.13` adds a value to the `class` of an **ExtensionError** below,
`upstream`: something outside this machine that the operation needs, such as a
git remote or a service, failed or did not answer. An adapter over HTTP answers
it with `502`. An older host cannot decode it, and reports the failure as
`host.extension-protocol-error` of class `internal` instead, so an extension
that fails with it should require `"^0.1.13"`. A child
that calls another extension's operations can be answered with it, and one that
decodes `class` against the `0.1.12` schema then fails; as with `0.1.4`, no
released extension does.

`0.1.14` adds links to a heading of a markdown file: an edge's `code` target
may carry `heading`, the heading's slug, where a line range carries `lines`,
and never both. It is absent from every other edge, but a child that decodes
edges against the `0.1.13` schema (a `code` target of only `path`, `rev` and
`lines`), as any built on an older `rdm-host` does, fails on such an edge, and
with it on the whole [`host/edges`](#calls) answer. The version stays within
`0.1` for the reason given above. An extension that reads edges should require
`"^0.1.14"`.

`0.1.15` adds the optional `id` of an entry of a **SourceListing**: a file's
git object, a submodule's commit. An older child ignores it, and an older host
sends none, so the change is additive. An extension that compares two
revisions by it should require `"^0.1.15"`, and must still take an absent `id`
as unknown. It also adds the methods `host/repo-read-object` and
`host/repo-reachable`; an extension that calls one should require the same.

The wire is the API's encoding, so the two numbers cannot move apart: a
change to the wire is a change to the API. The version is matched in two
places:

- the extension's manifest declares the range it works with, `api`
  (`"^0.1"`); the host refuses an extension whose range does not match its
  version (`ApiUnsupported`), before any call is made;
- `initialize` sends the host's version as `params.api`, so an extension
  can refuse early by failing `initialize`.

JSON-RPC's own framing version is fixed: every message carries
`"jsonrpc": "2.0"`.

## Process model

- **Started by path**, and only at a path the user trusted: `rdm` starts an
  executable extension only from a trust entry in the user's global config,
  never one found on `PATH` or named by a plan repo (see
  [Trust](extension-host.md#trust)). It runs with no arguments, inheriting
  rdm's environment and working directory — and the user's authority. stdin and stdout are pipes to the host; stderr is
  inherited, so diagnostics reach the user.
- **One child per extension per host.** Under the CLI a host lives for one
  command: the child is started at most once per command and exits with it.
  Under a long-running server a host, and so its children, may live longer.
- **Started lazily.** The host starts the child on the first `op/call` or
  `event` it sends it in a command, or at registration to read its manifest
  when the [manifest cache](#the-manifest-cache) has no entry for it. A
  command that involves none of its operations or events, with its manifest
  cached, never starts it.
- **stdout belongs to the protocol.** Anything else written to it — a stray
  debug print — breaks the protocol, and the host kills the child. Write
  diagnostics to stderr.
- **EOF on stdin is shutdown.** When the host is done it closes the child's
  stdin. The child should exit promptly; the host waits up to one second and
  then kills it. If rdm exits without closing it explicitly, the pipe still
  closes, so the child still sees EOF.

## Framing

- UTF-8 text, one JSON-RPC 2.0 object per line (newline-delimited JSON),
  each line ended by `\n` (a `\r` before it is tolerated). A line holds no
  raw line feed: JSON escapes them in strings.
- Every message is a **request** (`jsonrpc`, `id`, `method`, `params`) or a
  **response** (`jsonrpc`, `id`, and exactly one of `result` and `error`).
  `params` is always an object; `result` may be any JSON value, `null`
  included.
- **IDs are non-negative integers**, each side numbering its own requests;
  a response carries the ID of the request it answers. Notifications
  (requests without an `id`) are not part of the protocol.
- Write each line whole and flush it.

## Nesting

Requests nest strictly, one at a time.

- The host sends a request only to an idle child, and then waits. While it
  waits it accepts exactly two things on the child's stdout: the response
  with that request's ID, or a `host/*` request, which it answers inline
  (that may run other extensions, other children included) before waiting
  again.
- The child may send `host/*` requests only while it is handling one of the
  host's `op/call` or `event` requests, one at a time: it sends a request
  and reads lines until that request's response. While it waits, the host
  sends nothing else: re-entering an extension that is on the call stack is
  refused by the host (`host.reentrant`), and an event is never delivered to
  an extension on the call stack.
- `initialize`, `op/render` and `op/view` take no `host/*` request, and the
  child writes nothing while it is idle.

Anything else the host reads while it waits is a **protocol violation**, and
the host kills the child: a line that is not JSON or not UTF-8, a `jsonrpc`
other than `"2.0"`, a notification, a response to a request other than the
one outstanding, a request that is not a `host/*` method, or any request
while `initialize`, `op/render` or `op/view` is outstanding.

## Deadlines

Every `op/call`, `event`, `op/render` and `op/view` carries `deadline_ms`: how long the
child has to answer, in milliseconds, counted from when the host sent it.

- An operation call's deadline is the host's call deadline (60 s by
  default); an event's is its event deadline (10 s by default); a render's
  is the call deadline too, and a render that misses it, or crashes, makes
  the extension unavailable as a call would.
- **Each request has its own clock, and the child is judged on its own
  time.** The time the host spends answering each of the child's `host/*`
  requests is not the child's: its deadline moves back by that much. A
  `host/call` the child makes runs on a fresh deadline of its own, and
  however long it takes — even past what the caller had left — the
  caller's clock is stopped meanwhile. A child that spends 15 s of its own,
  then makes a `host/call` that takes 50 s, has used 15 s of a 60 s
  deadline. `deadline_ms` is sent once, with the request, so a child that
  times itself from it gives up early, never late.
- **An operation that fills a slot of a page is the exception: its deadline
  is fixed**, since the page waits for it. It is short (3 s by default) and
  does not move back, whatever `host/*` requests the child makes meanwhile;
  a `host/call` is due by the same instant, and one made after it is refused
  with `call-not-served`. `deadline_ms` says how long is left when the
  request is sent. A child that misses it is killed as any other is.
- A child that misses its deadline is **killed** (and reaped). The call
  fails with `host.deadline-exceeded`
  (`Error::DeadlineExceeded { extension, op, deadline_ms, elapsed_ms }`), or
  the event with `SubscriberFailure::DeadlineExceeded`; every write the call
  staged is discarded. `deadline_ms` is the deadline as set, and
  `elapsed_ms` the child's own time, without the host's answers.
- A killed child — and one that exits, closes its stdout or breaks the
  protocol (`host.extension-crashed`, or `SubscriberFailure::Crashed`) — is
  **unavailable for the rest of the host's life**: a later call fails with
  `host.extension-unavailable` before anything runs, and a later event with
  `SubscriberFailure::Unavailable`.
- Reading the manifest at registration is bounded by a startup deadline
  (10 s by default). A lazy start's `initialize` counts against the deadline
  of the call or event that started it.

## Errors

An `error` object is `{code, message, data?}`:

| Code | Meaning | `data` |
|---|---|---|
| `-32700` | parse error: the line is not JSON | — |
| `-32600` | invalid request: not a request or response this protocol accepts | — |
| `-32601` | method not found | — |
| `-32602` | invalid params: they do not decode as the method's | — |
| `-32603` | internal error: the receiver failed in no other way | — |
| `-32000` | host error: a `host/*` method failed | a **WireError** |
| `-32001` | extension error: the extension's `initialize`, `op/call`, `event`, `op/render` or `op/view` failed | an **ExtensionError** |

- **The extension's failure** is `-32001` with its `ExtensionError` —
  `{code, message, class}` — as `data`. The host reports it as it would a
  built-in's: an operation fails with that error, unchanged, and an event
  records it as `SubscriberFailure::Failed`.
- **A host error** is `-32000` with a **WireError** as `data`: every
  `rdm_host::Error` variant as data, so the child rebuilds the same error. An
  extension that passes a host error on (with `?`, in Rust) therefore fails
  with the same `ExtensionError` code on both transports. A `host/call` the
  adapter does not serve ([Guarding calls](extension-host.md#guarding-calls))
  is `{"code":"call-not-served","op":…,"reason":…}`; passed on, it is the
  `ExtensionError` `host.call-not-served` of class `refused`, which
  `rdm serve` answers as `403`.
- A `-32601` or `-32602` the child answers `op/call`, `event`, `op/render`
  or `op/view` with fails that request with `host.extension-protocol-error`; it does not
  stop the child.
- A response whose `warnings` member is not an array of **Warning**s is a
  protocol violation, as a line that is no message is: the host stops the
  child and the call fails with `host.extension-crashed`. A child built for protocol `0.1.0` answers `op/render`
  with `-32601`; it is sent one only when its manifest declares `renders`.

## The manifest cache

The host keeps each executable's manifest between commands — under the CLI
in `$XDG_CACHE_HOME/rdm/extensions`, else `~/.cache/rdm/extensions` — one
file per executable, named by the SHA-256 of its canonical path. An entry holds the
canonical path, the size and the modification time (seconds and
nanoseconds) the executable had **before** it was started to read the
manifest, and the manifest. It is a hit only while all three still match, so
replacing, rebuilding or touching the executable, or pointing a symlink at
another file, makes the next command start it to read the manifest again.

A file rewritten with the same size and modification time is not noticed by
the cache. When the host starts the child lazily it compares the
`initialize` manifest with the cached one; if they differ, the call fails
with `host.extension-crashed` ("its manifest changed since it was cached"),
the entry is dropped, and the next command reads the manifest afresh.

Failures are not cached: an extension that cannot start is retried on the
next command, and once fixed works without a touch. With a cached manifest a
broken extension is still listed — its operations are registered — and only
the calls that need it fail.

## Reserved names

`ui/render` and `ui/asset` (host to extension) are reserved and unused. What
they were kept for needs no method of its own: an extension fills a slot of
another's page with one of its operations, which the host sends as `op/call`
(the manifest's `slots`), and its own pages and assets are the manifest's
`routes` and `assets`. Every other `ui/*` name and
every other `host/*` name is reserved too.

## Schemas

Every schema here is in the host's JSON Schema subset
([`extension-host.md`](extension-host.md) § "The JSON Schema subset"). The
types that recur are given once, under [Types](#types); a schema that reads
`{ "$comment": "Name" }` (a keyword the subset accepts and ignores) stands
for the type **Name**'s schema.

### Types

**DocRef** — a document reference, `<kind>/<id>`, split at the first `/`
(an ID may itself contain `/`):

```json
{ "type": "string", "minLength": 3 }
```

**Doc** — a document as its full source text: the YAML frontmatter between
`---` lines, then the markdown body. A document crosses as text, never as
parsed data, so a value keeps its exact spelling.

```json
{ "type": "string" }
```

**Path** — a store-relative path (`projects/p/tasks/x.md`): forward slashes,
no leading `/`, no `.` or `..` segment. A filesystem path (a checkout) is a
UTF-8 string; a path that is not UTF-8 cannot cross.

```json
{ "type": "string", "minLength": 1 }
```

**Role** and **Facet**:

```json
{ "enum": ["source", "checkout"] }
```

```json
{ "enum": ["changes", "worktrees"] }
```

**CallContext** — the call's actor and its keyed entries:

```json
{
  "type": "object",
  "properties": {
    "actor": { "type": "string" },
    "entries": { "type": "object" }
  }
}
```

**Manifest** — as [`extension-host.md`](extension-host.md) § "Manifest"
describes it:

```json
{
  "type": "object",
  "required": ["name", "version", "api"],
  "properties": {
    "name": { "type": "string" },
    "version": { "type": "string" },
    "api": { "type": "string" },
    "requires": { "type": "object", "additionalProperties": { "type": "string" } },
    "operations": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["name", "summary", "input", "output"],
        "properties": {
          "name": { "type": "string" },
          "summary": { "type": "string" },
          "input": { "type": "object" },
          "output": { "type": "object" },
          "mutates": { "type": "boolean" },
          "renders": {
            "type": "array",
            "items": { "enum": ["human", "table", "markdown"] },
            "$comment": "formats the extension renders this operation's output in itself (0.1.1)"
          },
          "hints": {
            "type": "object",
            "properties": {
              "positional": { "type": "array", "items": { "type": "string" } },
              "env": { "type": "object", "additionalProperties": { "type": "string" } },
              "body": { "type": "string" }
            }
          }
        }
      }
    },
    "subscriptions": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["event", "kinds"],
        "properties": {
          "event": { "enum": ["pre-write", "validate", "post-write", "post-commit"] },
          "kinds": { "type": "array", "minItems": 1, "items": { "type": "string" } },
          "detail": { "enum": ["refs", "full"] }
        }
      }
    },
    "routes": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["method", "path", "op"],
        "properties": {
          "method": { "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"] },
          "path": { "type": "string" },
          "op": { "type": "string" },
          "produces": { "type": "array", "minItems": 1, "items": { "type": "string" } },
          "cookies": { "type": "array", "items": { "type": "string" } },
          "context": { "type": "object", "additionalProperties": { "type": "string" } },
          "page": {
            "type": ["string", "object"],
            "$comment": "\"source\", or {\"document\": \"<kind>\"}"
          },
          "title": { "type": "string", "minLength": 1, "$comment": "0.1.11" }
        }
      }
    },
    "assets": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["path", "media_type"],
        "$comment": "with exactly one of text and base64",
        "properties": {
          "path": { "type": "string" },
          "media_type": { "type": "string" },
          "text": { "type": "string" },
          "base64": { "type": "string" },
          "max_age": { "type": "integer", "minimum": 0 }
        }
      }
    },
    "slots": {
      "type": "array",
      "$comment": "0.1.11",
      "items": {
        "type": "object",
        "required": ["slot", "op"],
        "properties": {
          "slot": {
            "enum": ["task.aside", "phase.aside", "roadmap.header", "nav", "search.result"]
          },
          "op": { "type": "string" }
        }
      }
    },
    "fields": {
      "type": "array",
      "$comment": "0.1.10",
      "items": {
        "type": "object",
        "required": ["kind", "field", "schema"],
        "properties": {
          "kind": { "type": "string" },
          "field": { "type": "string" },
          "schema": { "type": "object" },
          "reference": {
            "type": "object",
            "required": ["rel"],
            "properties": { "rel": { "type": "string" } }
          }
        }
      }
    }
  }
}
```

**RouteRequest** — the `input` of the `op/call` that answers a route
(protocol `0.1.8`):

```json
{
  "type": "object",
  "required": ["method", "path", "mount", "params", "query", "media_type", "pages"],
  "properties": {
    "method": { "type": "string" },
    "path": { "type": "string" },
    "mount": { "type": "string" },
    "params": { "type": "object", "additionalProperties": { "type": "string" } },
    "query": {
      "type": "array",
      "items": { "type": "array", "items": { "type": "string" }, "minItems": 2 }
    },
    "media_type": { "type": "string" },
    "cookies": { "type": "object", "additionalProperties": { "type": "string" } },
    "body": { "$comment": "HttpBody" },
    "pages": {
      "type": "object",
      "required": ["fallback"],
      "properties": {
        "documents": { "type": "object", "additionalProperties": { "type": "string" } },
        "source": { "type": "string" },
        "fallback": { "type": "string" },
        "navigation": {
          "type": "array",
          "$comment": "0.1.11",
          "items": {
            "type": "object",
            "required": ["extension", "title", "path"],
            "properties": {
              "extension": { "type": "string" },
              "title": { "type": "string" },
              "path": { "type": "string" }
            }
          }
        }
      }
    }
  }
}
```

`pages` gives the page of each kind of document as a path pattern, whose
`{project}`, `{kind}` and `{id}`, or parameters in the order of the ID's
segments, the extension fills to link a document. A kind that is not in
`documents` has the `fallback` page. `navigation` lists the extensions' own
pages, each a path pattern whose only parameter, if any, is `{project}`.

**RouteResponse** — its `result`:

```json
{
  "type": "object",
  "required": ["status"],
  "additionalProperties": false,
  "properties": {
    "status": { "type": "integer" },
    "headers": { "type": "object", "additionalProperties": { "type": "string" } },
    "cookies": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["name", "value"],
        "properties": {
          "name": { "type": "string" },
          "value": { "type": "string" },
          "max_age": { "type": "integer", "minimum": 0 }
        }
      }
    },
    "body": { "$comment": "HttpBody" }
  }
}
```

The host checks more of a response than this schema says — which statuses,
headers and cookies it may hold, and that a body has a `media_type` — and
one that fails is an error that writes nothing: see
[Routes](extension-host.md#routes).

**HttpBody** — a request's or a response's body: `text`, or `base64` for
content that is not UTF-8, never both:

```json
{
  "type": "object",
  "properties": {
    "media_type": { "type": "string" },
    "text": { "type": "string" },
    "base64": { "type": "string" }
  }
}
```

**Event** — what a subscriber is sent (see
[`extension-host.md`](extension-host.md) § "Events"). `delta` is absent for
`post-commit`; `old` and `new` are present only under `"detail": "full"`.

```json
{
  "type": "object",
  "required": ["event", "context", "changes"],
  "properties": {
    "event": { "enum": ["pre-write", "validate", "post-write", "post-commit"] },
    "operation": { "type": "string" },
    "context": { "$comment": "CallContext" },
    "commit": { "type": "string" },
    "changes": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["kind", "id", "layout", "path"],
        "properties": {
          "kind": { "type": "string" },
          "id": { "type": "string" },
          "project": { "type": "string" },
          "layout": { "type": "string" },
          "path": { "type": "string" },
          "delta": {
            "type": "object",
            "required": ["action", "changed_fields", "body_changed"],
            "properties": {
              "action": { "enum": ["created", "modified", "deleted"] },
              "changed_fields": { "type": "array", "items": { "type": "string" } },
              "body_changed": { "type": "boolean" },
              "old": { "type": "string" },
              "new": { "type": "string" }
            }
          }
        }
      }
    }
  }
}
```

**Verdict** — a subscriber's answer: `"accept"`, or a refusal with its
reasons:

```json
{
  "type": ["string", "object"],
  "enum": ["accept"],
  "$comment": "or the object form below"
}
```

```json
{
  "type": "object",
  "required": ["refuse"],
  "additionalProperties": false,
  "properties": {
    "refuse": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["message"],
        "properties": {
          "doc": { "type": "string" },
          "message": { "type": "string" }
        }
      }
    }
  }
}
```

The subset has no `oneOf`, so a verdict is one of those two schemas: the
string `"accept"`, or `{"refuse": [...]}`.

**ExtensionError**:

```json
{
  "type": "object",
  "required": ["code", "message", "class"],
  "properties": {
    "code": { "type": "string" },
    "message": { "type": "string" },
    "class": { "enum": ["invalid-input", "not-found", "conflict", "refused", "upstream", "internal"] }
  }
}
```

**Warning** — a problem an operation worked around (protocol `0.1.2`): a
code namespaced by the extension and an actionable message:

```json
{
  "type": "object",
  "required": ["code", "message"],
  "properties": {
    "code": { "type": "string" },
    "message": { "type": "string" }
  }
}
```

**WireError** — a host error, tagged by `code` (the error's
`host.<code>` without the prefix), with the variant's fields beside it:

```json
{
  "type": "object",
  "required": ["code"],
  "properties": {
    "code": {
      "enum": [
        "unknown-operation", "invalid-input", "invalid-output", "reentrant",
        "nested-call-failed", "read-only-operation-wrote", "extension",
        "invalid-doc-ref", "document-not-found", "unknown-layout", "no-repository",
        "refused", "write-refused", "invalid-field", "write-in-event",
        "write-in-fragment", "unknown-slot",
        "extension-unavailable",
        "deadline-exceeded", "extension-crashed", "no-plan-repo", "top-level-only",
        "call-not-served", "kernel"
      ]
    },
    "op": { "type": "string" },
    "extension": { "type": "string" },
    "violations": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["pointer", "problem"],
        "properties": { "pointer": { "type": "string" }, "problem": { "type": "string" } }
      }
    },
    "stack": { "type": "array", "items": { "type": "string" } },
    "nested": { "type": "string" },
    "source": { "$comment": "ExtensionError" },
    "error": { "$comment": "ExtensionError" },
    "paths": { "type": "array", "items": { "type": "string" } },
    "doc": { "type": ["string", "null"] },
    "kind": { "type": "string" },
    "layout": { "type": "string" },
    "role": { "$comment": "Role" },
    "facet": { "$comment": "Facet" },
    "event": { "enum": ["pre-write", "validate", "post-write", "post-commit"] },
    "failures": { "type": "array", "items": { "type": "object" } },
    "path": { "type": "string" },
    "slot": { "type": "string" },
    "reason": { "type": "string" },
    "deadline_ms": { "type": "integer", "minimum": 0 },
    "elapsed_ms": { "type": "integer", "minimum": 0 },
    "message": { "type": "string" },
    "kernel": { "$comment": "WireKernelError" }
  }
}
```

Each `code` carries exactly the fields of its `rdm_host::Error` variant:
`unknown-operation {op}`, `invalid-input {op, violations}`,
`invalid-output {op, violations}`, `reentrant {op, extension, stack}`,
`nested-call-failed {op, nested, source}`,
`read-only-operation-wrote {op, paths}`, `extension {extension, op, error}`,
`invalid-doc-ref {doc}`, `document-not-found {doc}`,
`unknown-layout {kind, layout}`, `no-repository {role, facet}`,
`refused {op, event, failures}` (each failure an `EventFailure`:
`{extension, event, failure}`), `write-refused {path, doc}`,
`invalid-field {doc, field, extension, violations}`,
`write-in-event {event}`,
`write-in-fragment {}` (a write, or a call to a mutating operation, while the
child fills a slot of a page), `unknown-slot {slot}`, `extension-unavailable {extension, op}`,
`deadline-exceeded {extension, op, deadline_ms, elapsed_ms}`,
`extension-crashed {extension, op, message}`, `no-plan-repo {op}` (a host
operation called over a store that keeps no version-control state),
`top-level-only {op}` (a host operation called through `host/call`: the
host serves them at top level only, so a child that calls one gets this
before anything runs), `call-not-served {op, reason}`, `kernel {kernel}`.

**WireKernelError** — a kernel error, tagged by `error`:

```json
{
  "type": "object",
  "required": ["error"],
  "properties": {
    "error": {
      "enum": [
        "io", "invalid-path", "git", "body-at-revision-missing", "revision-unknown",
        "history-unavailable", "stale-write", "changeset-path-overwritten",
        "changeset-delete-path-recreated", "frontmatter-parse", "frontmatter-missing",
        "invalid-tag", "view-refused", "invalid-revision-input", "write-refused",
        "plan-repo-busy"
      ]
    },
    "message": { "type": "string" },
    "path": { "type": "string" },
    "sha": { "type": "string" },
    "item": { "type": "string" },
    "document": { "type": "string" },
    "revision": { "type": "string" },
    "problem": { "type": "string" },
    "line": { "type": "integer", "minimum": 1 },
    "column": { "type": "integer", "minimum": 1 },
    "tag": { "type": "string" },
    "value": { "type": "string" },
    "reason": { "type": "string" },
    "waited_secs": { "type": "integer", "minimum": 0 }
  }
}
```

Its fields by `error`: `io {message}`, `invalid-path {message}`,
`git {message}`, `body-at-revision-missing {path, sha}`,
`revision-unknown {sha}`, `history-unavailable`, `stale-write {item, path}`,
`changeset-path-overwritten {item, path}`,
`changeset-delete-path-recreated {item, path}`,
`frontmatter-parse {document?, revision?, problem, line?, column?}`,
`frontmatter-missing`, `invalid-tag {tag}`, `view-refused {message}`,
`invalid-revision-input {value}`, `write-refused {path, reason}`,
`plan-repo-busy {waited_secs}`. Two keep only their message: an I/O error's
kind and a kind's view-check error do not cross. `plan-repo-busy` is raised
while a flush, a commit or a discard waits for the plan repo, which no
`host/*` request does, so a child never receives it.

**ListedDoc** — one document `host/list` returns:

```json
{
  "type": "object",
  "required": ["doc", "path", "tags", "text"],
  "properties": {
    "doc": { "$comment": "DocRef" },
    "path": { "$comment": "Path" },
    "tags": { "type": "array", "items": { "type": "string" } },
    "text": { "$comment": "Doc" }
  }
}
```

**Edge** — one link: its source document, its target (a document, one
numbered part of a document, a source path with optional revision and line
range, or a commit), its relation, and where it is written. A field
locator's `path` is the display form (`notes[0].see`); `segments` is the same path as keys (strings) and list
indexes (integers), and is what decodes.

```json
{
  "type": "object",
  "required": ["source", "target", "rel", "locator"],
  "properties": {
    "source": { "$comment": "DocRef" },
    "target": {
      "type": "object",
      "$comment": "exactly one of doc, part, code, commit",
      "properties": {
        "doc": { "$comment": "DocRef" },
        "part": {
          "type": "object",
          "required": ["doc", "fragment", "number"],
          "properties": {
            "doc": { "$comment": "DocRef" },
            "fragment": { "type": "string" },
            "number": { "type": "integer", "minimum": 1 }
          }
        },
        "code": {
          "type": "object",
          "required": ["path"],
          "properties": {
            "path": { "type": "string" },
            "rev": { "type": "string" },
            "lines": {
              "type": "object",
              "required": ["start"],
              "properties": {
                "start": { "type": "integer", "minimum": 1 },
                "end": { "type": "integer", "minimum": 1 }
              }
            },
            "heading": { "type": "string", "$comment": "0.1.14; never beside lines" }
          }
        },
        "commit": {
          "type": "object",
          "required": ["rev"],
          "properties": { "rev": { "type": "string" } }
        }
      }
    },
    "rel": { "type": "string" },
    "locator": {
      "type": "object",
      "required": ["in"],
      "properties": {
        "in": { "enum": ["body", "part", "field"] },
        "start": { "type": "integer", "minimum": 0 },
        "end": { "type": "integer", "minimum": 0 },
        "part": { "type": "integer", "minimum": 0 },
        "path": { "type": "string" },
        "segments": { "type": "array", "items": { "type": ["string", "integer"] } }
      }
    }
  }
}
```

A `body` locator has `start` and `end` (byte offsets in the body); a `part`
locator `part`, `start` and `end`; a `field` locator `path`, `segments` and,
inside a part, `part`.

**TagUse**:

```json
{
  "type": "object",
  "required": ["tag", "count", "by_kind"],
  "properties": {
    "tag": { "type": "string" },
    "count": { "type": "integer", "minimum": 0 },
    "by_kind": {
      "type": "array",
      "items": { "type": "array", "minItems": 2, "items": { "type": ["string", "integer"] } }
    }
  }
}
```

`by_kind` is `[[kind, count], ...]`, in the order the kinds were read.

**SourceEntry** — what a source path holds at a revision; a file's bytes in
standard base64, so a binary file crosses intact:

```json
{
  "type": "object",
  "required": ["entry"],
  "properties": {
    "entry": { "enum": ["rev-missing", "path-missing", "blob", "tree", "gitlink"] },
    "base64": { "type": "string" }
  }
}
```

**SourceListing** — every file beneath a directory at a revision, at any
depth, or which miss occurred:

```json
{
  "type": "object",
  "required": ["listing"],
  "properties": {
    "listing": { "enum": ["rev-missing", "path-missing", "not-a-directory", "files"] },
    "files": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["path", "kind"],
        "properties": {
          "path": { "type": "string" },
          "kind": { "enum": ["file", "symlink", "gitlink"] },
          "id": { "type": "string", "$comment": "0.1.15; absent when unknown" }
        }
      }
    }
  }
}
```

`files` is present only when `listing` is `files`, and may be empty. Each
`path` is relative to the repository root, and they are ordered by their
bytes. A symlink is listed and never followed (`host/repo-read` answers the
path it names); a submodule is one `gitlink` entry with nothing beneath it.
`id` names the entry's content: two entries of one kind with the same `id`
hold the same. A `path` that is not UTF-8 in the repository is converted
lossily, and `host/repo-read` does not find it: `host/repo-read-object` reads
such a file by its `id`.

**LinkedWorktree**, **DirEntry**, **Revision** (`committed_at` in RFC 3339)
and **RepoLocation**:

```json
{
  "type": "object",
  "required": ["key", "branch", "path"],
  "properties": {
    "key": { "type": "string" },
    "branch": { "type": "string" },
    "path": { "type": "string" }
  }
}
```

```json
{
  "type": "object",
  "required": ["name", "kind"],
  "properties": { "name": { "type": "string" }, "kind": { "enum": ["file", "dir"] } }
}
```

```json
{
  "type": "object",
  "required": ["sha", "committed_at", "summary"],
  "properties": {
    "sha": { "type": "string" },
    "committed_at": { "type": "string" },
    "summary": { "type": "string" }
  }
}
```

```json
{
  "type": "object",
  "required": ["path", "git_checkout"],
  "properties": { "path": { "type": "string" }, "git_checkout": { "type": "boolean" } }
}
```

**Registry** — the registered kinds, in registration order, and the names
reserved against registration. A kind's view check, a function, does not
cross: in the child no kind has one.

```json
{
  "type": "object",
  "required": ["kinds"],
  "properties": {
    "kinds": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["name", "id", "layouts"],
        "properties": {
          "name": { "type": "string" },
          "id": { "type": "string" },
          "layouts": {
            "type": "array",
            "items": {
              "type": "object",
              "required": ["name", "template"],
              "properties": { "name": { "type": "string" }, "template": { "type": "string" } }
            }
          },
          "aliases": {
            "type": "array",
            "items": {
              "type": "object",
              "required": ["var", "form"],
              "properties": {
                "var": { "type": "string" },
                "form": { "enum": ["u32", "numbered-prefix"] },
                "field": { "type": "string", "description": "form u32: the frontmatter field the number is matched against" },
                "prefix": { "type": "string", "description": "form numbered-prefix: the prefix, before `<digits>-`, stripped to find a bare stem" }
              }
            }
          },
          "roles": {
            "type": "object",
            "properties": {
              "title": { "type": "string" },
              "status": { "type": "string" },
              "searchable": { "type": "boolean" },
              "ref_keys": { "type": "array", "items": { "type": "string" } },
              "commit": { "type": "string" },
              "statuses": {
                "type": "array",
                "items": {
                  "type": "object",
                  "required": ["value", "stage"],
                  "properties": {
                    "value": { "type": "string" },
                    "stage": { "enum": ["pending", "in-progress", "needs-review", "reviewed", "done", "blocked", "wont-fix"] }
                  }
                }
              }
            }
          },
          "references": {
            "type": "array",
            "items": {
              "type": "object",
              "required": ["field", "rel", "relative"],
              "properties": {
                "field": { "type": "string" },
                "rel": { "type": "string" },
                "relative": { "type": "string" },
                "backlinks": { "enum": ["hidden", "waypoint", "onward"] },
                "link_floor": { "type": "boolean" }
              }
            }
          },
          "parts": {
            "type": "object",
            "required": ["field", "number", "body"],
            "properties": {
              "field": { "type": "string" },
              "name": { "type": "string" },
              "number": { "type": "string" },
              "body": { "type": "string" },
              "fragment": { "type": "string", "description": "what a link names one part with: `c` makes part 2 `rdm:<kind>/<id>#c2`; absent, parts are not linkable" }
            }
          },
          "contributed": {
            "type": "array",
            "$comment": "the fields extensions add to the kind (0.1.10)",
            "items": {
              "type": "object",
              "required": ["extension", "field"],
              "properties": {
                "extension": { "type": "string" },
                "field": { "type": "string" },
                "rel": { "type": "string", "description": "the relation of the links in a reference field" }
              }
            }
          }
        }
      }
    },
    "reserved": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["name", "note"],
        "properties": { "name": { "type": "string" }, "note": { "type": "string" } }
      }
    }
  }
}
```

**Fallible** — a value or the reason there is none, for the facts an
adapter records (`host/repo-location`, `host/repo-item`): `{"ok": value}` or
`{"err": "why"}`:

```json
{
  "type": "object",
  "properties": { "ok": {}, "err": { "type": "string" } }
}
```

## Host to extension

### `initialize`

Asks for the manifest. Sent once, when the child starts.

Params:

```json
{
  "type": "object",
  "required": ["api"],
  "properties": { "api": { "type": "string", "$comment": "the host's API_VERSION" } }
}
```

Result:

```json
{
  "type": "object",
  "required": ["manifest"],
  "properties": { "manifest": { "$comment": "Manifest" } }
}
```

An `-32001` answer refuses the extension with that error
(`ManifestFailed`); any other failure — exiting, timing out, a malformed
answer — refuses it with `host.initialize-failed`.

### `op/call`

Runs one of the manifest's operations. `input` has already been validated
against the operation's input schema; the host validates the result against
its output schema.

Params:

```json
{
  "type": "object",
  "required": ["op", "input", "context", "deadline_ms"],
  "properties": {
    "op": { "type": "string" },
    "input": {},
    "context": { "$comment": "CallContext" },
    "deadline_ms": { "type": "integer", "minimum": 0 }
  }
}
```

Result: the operation's output, any JSON value its output schema allows.

The response may carry the operation's warnings beside `result`, as a
`warnings` member (protocol `0.1.2`):

```json
{
  "type": "array",
  "items": { "$comment": "Warning" }
}
```

It is sent only with a `result`, and only when there are any: a response
without warnings is the line `0.1.1` sent. The host ignores it on an error,
and on an answer to any other method; it records each warning, in order,
after those of any operation the child called through `host/call`, and
returns them to the outermost caller once with the top-level call's
outcome. They are a member of the message, not of the result, because the
result is the operation's bare output, which may be any JSON value (an
array, or an object with a `warnings` key of its own). In Rust, an
extension records one with `Host::warn`; `serve` sends them, and drops
those recorded while an `event` is handled.

### `event`

Delivers an event the manifest subscribes to. While it is handled the host
is read-only: a write fails with `host.write-in-event` (through the store
port, `write-refused`), and so does a `host/call` to a mutating operation.

Params:

```json
{
  "type": "object",
  "required": ["event", "deadline_ms"],
  "properties": {
    "event": { "$comment": "Event" },
    "deadline_ms": { "type": "integer", "minimum": 0 }
  }
}
```

Result: a **Verdict**.

### `op/render`

Renders an operation's output as text, in a format the operation's spec
declares in `renders` (protocol `0.1.1`). The host sends it only after the
operation succeeded, with its output, and only for a declared format; for
any other format the adapter renders the output itself. Rendering is pure:
the child makes no `host/*` request while it answers (one is a protocol
violation, and the host kills the child). Its deadline is the call
deadline.

Params:

```json
{
  "type": "object",
  "required": ["op", "format", "output", "deadline_ms"],
  "properties": {
    "op": { "type": "string" },
    "format": { "enum": ["human", "table", "markdown"] },
    "output": { "$comment": "the operation's output, as its call returned it" },
    "deadline_ms": { "type": "integer", "minimum": 0 }
  }
}
```

Result:

```json
{
  "type": "object",
  "required": ["text"],
  "properties": { "text": { "type": "string", "$comment": "printed as given" } }
}
```

A `-32001` answer fails the render with the extension's error; `rdm` then
prints its generic rendering of the output, with a warning, and the command
still succeeds.

### `op/view`

Describes an operation's output in the shared rendering vocabulary, for an
operation whose spec sets `view` (protocol `0.1.7`); the adapter renders
the view as text or markdown (see
[the rendering framework](extension-host.md#describing-output-the-rendering-framework)).
It is sent as `op/render` is: only after the operation succeeded, with its
output, only for an operation that sets `view`, within the call deadline,
and the child makes no `host/*` request while it answers.

Params:

```json
{
  "type": "object",
  "required": ["op", "output", "deadline_ms"],
  "properties": {
    "op": { "type": "string" },
    "output": { "$comment": "the operation's output, as its call returned it" },
    "deadline_ms": { "type": "integer", "minimum": 0 }
  }
}
```

Result:

```json
{
  "type": "object",
  "required": ["view"],
  "properties": {
    "view": {
      "type": "object",
      "properties": {
        "blocks": {
          "type": "array",
          "items": {
            "type": "object",
            "required": ["block"],
            "properties": {
              "block": { "enum": ["heading", "fields", "table", "list", "text", "body", "quote", "hint"] }
            },
            "$comment": "heading {level, text}; fields {fields: [{label, value}]}; table {columns, rows, empty?}; list {items}; text {text}; body {text}; quote {text}; hint {text, next?: {op, input}, label?}"
          }
        }
      }
    }
  }
}
```

A `-32001` answer fails the view with the extension's error; `rdm` then
prints its generic rendering of the output, with a warning, and the command
still succeeds.

## Extension to host

Each `host/*` method is one method of the `Host` trait
([`extension-host.md`](extension-host.md) § "The `Host` an extension sees"),
with the same meaning and the same errors, carried as `-32000`. Four `Host`
methods have no message: `deadline_is_fixed()` is the host's own, `context()` and `deadline()` come from the request
being handled (`params.context`, or `params.event.context`, and
`deadline_ms`), and `kinds()` is fetched once with `host/kinds` and kept.

A method that takes no params takes `{}`. A receiver ignores params members
it does not know.

### Documents

| Method | Params | Result |
|---|---|---|
| `host/kinds` | `{}` | **Registry** |
| `host/list` | `{query}` | array of **ListedDoc** |
| `host/get` | `{project, doc, at?}` | **Doc** or `null` |
| `host/put` | `{project, doc, content}` | `null` |
| `host/delete` | `{project, doc}` | `null` |
| `host/relocate` | `{project, doc, to_layout}` | `null` |
| `host/edges` | `{project, filter?, from?, to?}` | array of **Edge** |
| `host/tag-counts` | `{project, kinds?}` | array of **TagUse** |
| `host/last-changes` | `{project, docs}` | **LastChanges** (`0.1.12`) |
| `host/contributed` | `{kind, content}` | array of **Contributed** (`0.1.10`) |

```json
{ "$comment": "host/list params",
  "type": "object", "required": ["query"],
  "properties": { "query": {
    "type": "object", "required": ["project"],
    "properties": {
      "project": { "type": "string" },
      "kinds": { "type": "array", "items": { "type": "string" } },
      "tags": { "type": "array", "items": { "type": "string" } },
      "fields": { "type": "array", "items": {
        "type": "object", "required": ["field", "equals"],
        "properties": { "field": { "type": "string" }, "equals": { "type": "string" } } } } } } } }
```

```json
{ "$comment": "host/get params",
  "type": "object", "required": ["project", "doc"],
  "properties": { "project": { "type": "string" }, "doc": { "$comment": "DocRef" },
                  "at": { "type": "string" } } }
```

```json
{ "$comment": "host/put params",
  "type": "object", "required": ["project", "doc", "content"],
  "properties": { "project": { "type": "string" }, "doc": { "$comment": "DocRef" },
                  "content": { "$comment": "Doc" } } }
```

```json
{ "$comment": "host/delete params",
  "type": "object", "required": ["project", "doc"],
  "properties": { "project": { "type": "string" }, "doc": { "$comment": "DocRef" } } }
```

```json
{ "$comment": "host/relocate params",
  "type": "object", "required": ["project", "doc", "to_layout"],
  "properties": { "project": { "type": "string" }, "doc": { "$comment": "DocRef" },
                  "to_layout": { "type": "string" } } }
```

```json
{ "$comment": "host/edges params; each filter list ORs its values, an empty one accepts every edge",
  "type": "object", "required": ["project"],
  "properties": {
    "project": { "type": "string" },
    "filter": { "type": "object", "properties": {
      "source_kinds": { "type": "array", "items": { "type": "string" } },
      "target_kinds": { "type": "array", "items": { "type": "string" } },
      "rels": { "type": "array", "items": { "type": "string" } },
      "fields": { "type": "array", "items": { "type": "string" } } } },
    "from": { "$comment": "DocRef" },
    "to": { "$comment": "DocRef" } } }
```

```json
{ "$comment": "host/tag-counts params; every kind when kinds is empty",
  "type": "object", "required": ["project"],
  "properties": { "project": { "type": "string" },
                  "kinds": { "type": "array", "items": { "type": "string" } } } }
```

```json
{ "$comment": "host/last-changes params",
  "type": "object", "required": ["project", "docs"],
  "properties": { "project": { "type": "string" },
                  "docs": { "type": "array", "items": { "$comment": "DocRef" } } } }
```

```json
{ "$comment": "LastChanges: docs only when state is known, one for each document asked, in the order asked",
  "type": "object", "required": ["state"],
  "properties": {
    "state": { "enum": ["not-indexed", "reading", "known"] },
    "docs": { "type": "array", "items": {
      "type": "object", "required": ["uncommitted"],
      "properties": {
        "commit": { "$comment": "Revision: the last commit that changed the document" },
        "uncommitted": { "type": "boolean" } } } } } }
```

`not-indexed` says that the host keeps no index of the plan repo's history: a
command's host does not, and neither does `rdm serve` over a plan root that is
no git repository. `reading` says that it is reading the history for the first
time, or afresh after the repo's HEAD went to a commit that does not descend
from the one before; the answer will be known later, and the host does not wait
for it. Neither is an error: go on without the dates.

In a `known` answer, `commit` is absent for a document no commit ever changed.
A document moved between its kind's layouts (archived) has one history over all
of them; one that was deleted has the commit that deleted it. `uncommitted` is
whether what is stored of the document now, by any session and in this call,
differs from what is committed. A `docs` entry that names no document path fails
the whole request (`invalid-doc-ref`), in every state
([`extension-host.md`](extension-host.md#last-commits-kept-between-calls)).

```json
{ "$comment": "host/contributed params: a document of a kind, already read",
  "type": "object", "required": ["kind", "content"],
  "properties": { "kind": { "type": "string" }, "content": { "$comment": "Doc" } } }
```

```json
{ "$comment": "Contributed: a field an extension adds to the kind, as the document has it",
  "type": "object", "required": ["extension", "field", "value"],
  "properties": {
    "extension": { "type": "string" },
    "field": { "type": "string" },
    "value": { "$comment": "any JSON value, typed by the field's schema" },
    "problems": { "type": "array", "items": {
      "type": "object", "required": ["pointer", "problem"],
      "properties": { "pointer": { "type": "string" }, "problem": { "type": "string" } } } } } }
```

### The workspace

The repositories the caller attached, by role. A facet the caller did not
attach fails with `no-repository`.

| Method | Params | Result |
|---|---|---|
| `host/repo-attached` | `{role, facet}` | boolean |
| `host/repo-location` | `{role}` | **Fallible** of **RepoLocation**, or `null` |
| `host/repo-distinct-error` | `{role}` | string or `null` |
| `host/repo-item` | `{role}` | **Fallible** of **DocRef**, or `null` |
| `host/plan-location` | `{}` | **RepoLocation** or `null` |
| `host/repo-rev-parse` | `{role, rev}` | string or `null` |
| `host/repo-read` | `{role, rev, path}` | **SourceEntry** |
| `host/repo-list` | `{role, rev, dir}` | **SourceListing**; `dir` is a path from the repository root, `""` for the root itself |
| `host/repo-read-object` | `{role, id}` | the `blob` **SourceEntry** of the file or symlink a listing gives that `id`, or `null` when the repository has no reads by ID; an `id` of no file is an error (0.1.15) |
| `host/repo-diff` | `{role, base, head, path}` | string or `null` |
| `host/repo-merge-base` | `{role, a, b}` | string or `null` |
| `host/repo-current-branch` | `{role}` | string or `null` |
| `host/repo-reachable` | `{role, commit}` | boolean: whether `commit`, a full hash, is in the history of a branch, a remote-tracking branch, a tag or `HEAD` (0.1.15) |
| `host/worktree-list` | `{role}` | array of **LinkedWorktree** |
| `host/worktree-status` | `{role, checkout}` | string |
| `host/worktree-branch` | `{role, checkout}` | string or `null` |
| `host/worktree-head` | `{role, checkout}` | string |
| `host/worktree-resolve-commit` | `{role, checkout, rev}` | string |
| `host/worktree-is-ancestor` | `{role, checkout, ancestor, descendant}` | boolean |
| `host/worktree-merge-base` | `{role, checkout, a, b}` | string |
| `host/worktree-changed-paths` | `{role, checkout, base, head}` | array of string |
| `host/worktree-diff` | `{role, checkout, base, head}` | string |
| `host/worktree-common-dir` | `{role, checkout}` | string |
| `host/worktree-canonical-path` | `{role, path}` | string |

Every member a params object here names is required and a string, except
`role` (**Role**) and `facet` (**Facet**). For example,
`host/worktree-is-ancestor`:

```json
{
  "type": "object",
  "required": ["role", "checkout", "ancestor", "descendant"],
  "properties": {
    "role": { "enum": ["source", "checkout"] },
    "checkout": { "type": "string" },
    "ancestor": { "type": "string" },
    "descendant": { "type": "string" }
  }
}
```

### The store port

The path-level face of the same store, staged content first. These fail
with a `kernel` **WireError**.

| Method | Params | Result |
|---|---|---|
| `host/read-path` | `{path}` | string |
| `host/path-exists` | `{path}` | boolean |
| `host/list-dir` | `{path}` | array of **DirEntry** |
| `host/write-path` | `{path, content}` | `null` |
| `host/delete-path` | `{path}` | `null` |
| `host/head` | `{}` | string |
| `host/read-path-at` | `{path, rev}` | string |
| `host/resolve-revision` | `{rev}` | string or `null` |
| `host/path-revisions` | `{path}` | array of **Revision** |

As for the workspace, every member is a required string; `path` is a
**Path**.

### Calls

`host/call` calls another operation through the host: its input is
validated, a call into an extension on the call stack is refused
(`reentrant`), and its writes join the one changeset. A nested call that
fails after staging a write fails the whole top-level call
(`nested-call-failed`), whatever the caller does with the error.

Params:

```json
{
  "type": "object",
  "required": ["op", "input"],
  "properties": { "op": { "type": "string" }, "input": {} }
}
```

Result: the operation's output. A `host/call` response never carries
`warnings`: the host records the nested operation's warnings itself, so
the child never receives them and cannot send them on a second time.

`host/fragments` (`0.1.11`) asks the other extensions what they put in a slot
of the page the child is rendering
([`extension-host.md`](extension-host.md) § "The `Host` an extension sees").
Only a host that serves pages asks any; elsewhere the result is empty. An
extension that is on the call stack, the child itself first, is left out.

Params:

```json
{
  "type": "object",
  "required": ["query"],
  "properties": { "query": {
    "type": "object", "required": ["slot"],
    "properties": {
      "slot": { "enum": ["task.aside", "phase.aside", "roadmap.header", "nav", "search.result"] },
      "project": { "type": "string" },
      "doc": { "$comment": "DocRef: the document the page shows" },
      "docs": { "type": "array", "items": { "$comment": "DocRef: the hits, for search.result" } },
      "at": { "type": "string", "description": "the revision shown" } } } }
}
```

Result: an array of **Fragment**, in the order the extensions were given; one
with nothing to show has none.

```json
{ "$comment": "Fragment: exactly one of html, docs and failed",
  "type": "object", "required": ["extension"],
  "properties": {
    "extension": { "type": "string" },
    "html": { "type": "string" },
    "docs": { "type": "object", "additionalProperties": { "type": "string" },
              "$comment": "search.result: HTML by DocRef" },
    "failed": { "type": "object", "required": ["kind", "message"],
      "properties": {
        "kind": { "enum": ["deadline", "busy", "crashed", "unavailable", "failed", "time-spent"] },
        "message": { "type": "string" } } } } }
```

The operation of the extension that is asked gets, as its `op/call` `input`,
the members of the query beside its `mount` and the canonical `pages`, as a
**RouteRequest** has them, and answers with a **SlotAnswer**:

```json
{ "$comment": "SlotAnswer: html for every slot but search.result, docs for that one, {} for nothing",
  "type": "object", "additionalProperties": false,
  "properties": {
    "html": { "type": ["string", "null"] },
    "docs": { "type": "object", "additionalProperties": { "type": "string" },
              "$comment": "by DocRef, each one that was sent" } } }
```

## A transcript

The host starts the child to read its manifest, then runs `acme.title`,
during which the child reads a document, and which answers with one
warning. `→` is the host writing to the
child's stdin, `←` the child writing to its stdout; each is one line.

```text
→ {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"api":"0.1.15"}}
← {"jsonrpc":"2.0","id":1,"result":{"manifest":{"name":"acme","version":"1.0.0","api":"^0.1","operations":[{"name":"acme.title","summary":"A task's title","input":{"type":"object","required":["id"],"properties":{"id":{"type":"string"}}},"output":{"type":"object"},"mutates":false}]}}}
→ {"jsonrpc":"2.0","id":2,"method":"op/call","params":{"op":"acme.title","input":{"id":"fix-it"},"context":{"actor":"ed"},"deadline_ms":60000}}
← {"jsonrpc":"2.0","id":1,"method":"host/get","params":{"project":"rdm","doc":"task/fix-it"}}
→ {"jsonrpc":"2.0","id":1,"result":"---\ntitle: Fix it\nstatus: open\n---\n\nThe body.\n"}
← {"jsonrpc":"2.0","id":2,"result":{"title":"Fix it"},"warnings":[{"code":"acme.untitled-body","message":"task fix-it has no heading — using its title"}]}
```

The child's own request is its ID 1, the host's `op/call` the host's ID 2;
each side numbers its own. Had the document not existed, the host would
have answered `host/get` with `"result":null`; had the project's kind not
been registered, with

```text
→ {"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"`nope/fix-it` names no document: …","data":{"code":"invalid-doc-ref","doc":"nope/fix-it"}}}
```

An extension mounted by `rdm serve` answers its routes the same way. This
one declares `{"method":"GET","path":"/greet/{name}","op":"acme.greet"}`,
and a browser asks for `/x/acme/greet/ed`:

```text
→ {"jsonrpc":"2.0","id":3,"method":"op/call","params":{"op":"acme.greet","input":{"method":"GET","path":"/x/acme/greet/ed","mount":"/x/acme","params":{"name":"ed"},"query":[],"media_type":"text/html","cookies":{},"pages":{"documents":{"task":"/projects/{project}/tasks/{task}"},"fallback":"/projects/{project}/docs/{kind}/{id}"}},"context":{},"deadline_ms":60000}}
← {"jsonrpc":"2.0","id":3,"result":{"status":200,"body":{"media_type":"text/html; charset=utf-8","text":"<h1>Hello, ed</h1>"}}}
```

When the command ends, the host closes the child's stdin; the child exits.
