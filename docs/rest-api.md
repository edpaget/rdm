# REST API

rdm includes a REST API server for programmatic integrations beyond the CLI.

## Starting the Server

[Running the server](guides/running-the-server.md) is a guide to running it on your own
machine or sharing it over Tailscale or Cloudflare Tunnel. This page is the reference.

```bash
rdm serve --port 8400
rdm serve --autocommit --changeset web-ui   # commit every mutation, into changeset web-ui
rdm serve --allowed-host rdm.example        # also answer for the hostname rdm.example
```

`rdm serve` is the only way to start the server; there is no separate
`rdm-server` binary. It binds to `127.0.0.1` by default. Use `--bind` to
change the bind address. `--autocommit` and `--changeset <ID>` are described
under [Committing on every mutation](#committing-on-every-mutation).

While bound to loopback, the server answers only for a loopback hostname.
`--allowed-host <HOST>` adds another; repeat it for more. Or set
`RDM_SERVER_ALLOWED_HOSTS` to a comma-separated list. Any flag replaces the
variable; the two do not merge. A value that is not a plain hostname (one with
a scheme, port, path or wildcard, or an IPv6 address) stops the start. See
[Request-forgery check](#request-forgery-check).

The `--access-*` flags limit what each request may do by what a proxy in front of
the server says of its user, or by what a service of yours answers. Without
them, every request may do everything the server does. See [Access levels](#access-levels).

`--allow-sync` lets requests fetch, pull and push the plan repo's git remotes,
and `--sync-timeout <SECONDS>` says how long one may wait. See
[Syncing with a remote](#syncing-with-a-remote).

`rdm serve` does not start while your own configuration
(`~/.config/rdm/config.toml`) is malformed or cannot be read, since that file
can limit access too.

The server serves the same extensions the CLI runs: every built-in this build
compiles in, then each executable extension the global config trusts. It
refuses to start, naming what is unmet, on a plan repo whose `rdm.toml`
requires an extension this machine does not provide, as every `rdm` command
does.

On stderr, at start, it names each extension the host refused. One reason
only a server has is an extension whose routes collide with a path already
taken: see [Extension routes](#extension-routes-xextension). A required
extension refused for that stops the start.

## Endpoints

The server itself answers `/healthz`, [`/ops`](#operations-ops) and
[`/projects/:project/docs`](#documents-projectsprojectdocs). Every other
route is an extension's. The project pages and resources below, `/`, the
review forms, `/static/*` and `/favicon.ico` are the built-in `web`
extension's (`rdm-ext-web`), mounted at `/`; any other extension's are under
[`/x/<extension>/`](#extension-routes-xextension). All endpoints accept and
return JSON by default.

A build of `rdm` without the `ext-web` feature serves `/healthz`, `/ops`,
`/docs` and `/x/…` only: `/`, `/projects` and the rest are `404`. There
`--quick-filter` is accepted, with a warning that no page shows it.

| Method | Path | Description |
|--------|------|-------------|
| `GET` | `/projects` | List all projects |
| `GET` | `/projects/:project/roadmaps` | List roadmaps with progress |
| `GET` | `/projects/:project/roadmaps/:roadmap` | Show roadmap details with phases |
| `POST` | `/projects/:project/roadmaps` | Create a new roadmap |
| `PATCH` | `/projects/:project/roadmaps/:roadmap/phases/:phase` | Update a phase |
| `GET` | `/projects/:project/tasks` | List tasks with optional filters |
| `GET` | `/projects/:project/tasks/:task` | Show task details |
| `POST` | `/projects/:project/tasks` | Create a new task |
| `PATCH` | `/projects/:project/tasks/:task` | Update a task |
| `GET` | `/projects/:project/annotations?target=…` | List what annotates a code location (see [Code-location annotations](#code-location-annotations)) |
| `GET` | `/x/citations/projects/:project/tour?base=…&head=…` | Show a change of the source repository in the order of the documents it cites (see [The tour of a change](#the-tour-of-a-change)) |
| `GET` | `/ops` | List every registered operation (see [Operations](#operations-ops)) |
| `GET` | `/ops/:name` | Describe one operation: its summary, input and output schemas, `mutates` |
| `POST` | `/ops/:name` | Run one operation (see [Operations](#operations-ops)) |
| `GET` | `/projects/:project/docs` | List the registered kinds of document (see [Documents](#documents-projectsprojectdocs)) |
| `GET` | `/projects/:project/docs/:kind` | List a kind's documents |
| `GET` | `/projects/:project/docs/:kind/:id` | Show one document; the id may hold slashes (a phase is `<roadmap>/<stem>`) |
| `GET` | `/projects/:project/docs/:kind/:id?view=history` | List the commits that changed a document, with their diffs (see [A document's history](#a-documents-history)) |

## Extension routes: `/x/<extension>`

The HTTP routes and assets of a trusted executable extension, and of the
built-in `citations` one ([The tour of a change](#the-tour-of-a-change)),
declared in the manifest
([HTTP routes and assets](extension-host.md#http-routes-and-assets)),
are served under `/x/<extension>/`. Each is subject to everything a
first-party route is:

- the [request-forgery check](#request-forgery-check), before the extension
  is called, and no way to send a CORS header;
- a `400` for a request whose `Content-Type` is not visible ASCII or is there
  more than once, so the extension never takes it for one without a type;
- [content negotiation](#content-negotiation) over the media types the route
  declares;
- one top-level call, so one changeset, passing the `pre-write`, `validate`
  and `post-write` subscribers; an answer of `400` or more writes nothing;
- the [policy](#policy) on local operations and local source repositories,
  for every call it makes.

A path no route answers is `404`, and one that has routes for other methods
only is `405` with `Allow`. `HEAD` is answered by the `GET` route. An
extension with a route or an asset that could answer a path another one
already does is refused whole, and `GET /ops` lists it under `refused`.

**An extension's pages.** A route its manifest gives a title is a page: its
HTML is wrapped in the layout of the other pages, which list it in their
navigation. It keeps its status and headers, but not an `ETag` or
`Last-Modified`. JSON and redirects are passed on as they are. See
[Extension pages](extension-host.md#extension-pages).

**Assets** (the `web` extension's included) have an `ETag`, and answer
`304` to a matching `If-None-Match`; their `Cache-Control` is `no-cache`, or
`public, max-age=<n>` when they declare one.

## Routes run host operations

Every route reads and writes plan data only through the operations of the
host the server is given — the same operations `rdm` commands and
[`/ops`](#operations-ops) run. The server itself depends on no extension.
Each project route is answered by an operation of `web`
(`GET …/tasks/:task` by `web.task`), which calls the extensions' own; a
subscriber sees `web`'s as the event's `operation`.

- **One session per request.** A request's host calls share one store, one
  call context and one workspace. A write is one top-level call, so it
  passes through the `pre-write`, `validate` and `post-write` subscribers
  like any other: a subscriber's refusal is `409` and writes nothing. A
  review form post refused that way answers `409` too — the HTML error
  page, or Problem Details for the enhanced client — where its other
  failures redirect back to the page with the message.
- **Bodies are operation outputs.** A resource's data is its read
  operation's output (`task.show`, `phase.show`, `roadmap.show`,
  `review.show`, a list's items), or a write's mutating operation's output,
  with `_links` and `_embedded` added. Its keys are those
  `rdm <kind> show --format json` prints, and `last_changed` and
  `uncommitted` (below), which a command never prints.
- **`X-Rdm-Actor: <name>`** names the actor of every call the request makes
  (trimmed; blank is none). It is the client's own word: with
  [access levels](#access-levels) on, it is ignored, and the actor is the user
  the proxy or the authorization hook names. `review.start` takes it as the
  author when none is given (`POST /projects/:project/reviews` still defaults a blank
  `author` to `api`), `review.list`'s `mine` reads it, and a gate override
  records it.
- **`override_gate: "<reason>"`** on `PATCH …/tasks/:task` and
  `PATCH …/roadmaps/:roadmap/phases/:phase` is the call's `gate.override`
  entry, as `--override-gate <reason>` is for `rdm task update`: it moves the
  item to `reviewed` past an enforcing gate and records the reason and
  actor. Without an `X-Rdm-Actor` it is `400`; on a disabled gate, or with a
  status other than `reviewed`, it is refused as the gates extension refuses
  it.
- **The workspace.** Every call on a project is given that project's source
  repository: its configured local `source.repo` only — never the server's
  working directory, and never the plan repo — or, without one, the note
  saying why, which change-review and annotation reads report verbatim. It
  is also given where the plan repo is. A server has no checkout, so none is
  attached.
- **The task list's `status`.** `GET …/tasks?status=<s>` lists the tasks in
  status `s` (`all` for every one), as `rdm task list --status` does. With
  no `status`, `show_completed=true` lists every task, and otherwise the
  tasks in a non-terminal status (neither `done` nor `wont-fix`) are listed.
- **Tags.** `?tag=<tag>` limits `GET …/roadmaps`, `GET …/roadmaps/:roadmap/phases`
  and `GET …/tasks` to what has the [tag](specs/plan-data/tags.md), and the
  phases embedded in `GET …/roadmaps/:roadmap`. It takes one tag: given twice
  it is `400`. `GET …/roadmaps/:roadmap/phases` is a list for programs; a
  request for HTML is redirected to the roadmap's page, with its `?tag=`. A
  `POST` or `PATCH` of a roadmap, phase or task takes `tags: ["…"]`, which
  replaces the ones there, and `tags: []` removes them all. For a roadmap or a
  phase, `clear_tags: true` does so too, and with `tags` beside it the request
  is `400`.
- **Submitting a review.** `POST …/reviews/:review_id/submit` passes its
  `summary` to `review.submit` as the summary. A blank summary that would
  replace a non-empty one is refused (`400`); the submit form sends none
  when its summary is blank.
- Roadmap responses and pages carry the computed roadmap `status`
  (`not-started`, `in-progress` or `done`).
- **`last_changed` and `uncommitted`** say when a roadmap, phase or task last
  changed, over a plan root that is a git repository; over any other neither
  is there. They are on each item of the lists of roadmaps, phases and tasks,
  on the roadmap, phase and task resources, and on each phase embedded in a
  roadmap.

  | The item | `last_changed` | `uncommitted` |
  |---|---|---|
  | is committed as it is | the date of its last commit | absent |
  | was edited since its last commit | that commit's date still | `true` |
  | was never committed | absent | `true` |
  | is not known: the history is still being read, just after the server started, or cannot be read | absent | absent |

  - The date is `YYYY-MM-DD`, the UTC day of the commit's committer date.
  - A roadmap's date is the newest of its own document's and its phases', and
    it is uncommitted when any of them is. `?tag=` changes the phases shown,
    not what the date covers.
  - Under `?at=<sha>` both describe the item as it is now, as every field but
    the body does.
  - The answer to a write has neither; read the item again.
  - A history that cannot be read fails no request: `/ops` reports it in
    `warnings`, as `roadmaps.last-changed-unavailable` or
    `tasks.last-changed-unavailable`.
- **`rdm:history`** in the `_links` of a roadmap, phase or task resource is
  [the document's history](#a-documents-history), which its page links to as
  well. Neither has the link when the plan repo has no history.

## Operations: `/ops`

Every operation the server's host registers — the built-ins' and the trusted
executables' alike, as `rdm op list` lists them — is offered at
`POST /ops/<name>`, under the policy below.

`GET /ops` lists them, with the extensions refused at registration, in the
shape `rdm op list --format json` prints (`{"operations": [...], "refused":
[...]}`; each operation is its spec plus `extension`). `GET /ops/<name>` gives
one operation's spec. Both answer in JSON, HAL (with `_links.self`, and
`rdm:operation` links from the list, a `collection` link from one operation)
and HTML. An unregistered name is `404`.

- **Request.** The operation's input as a JSON object
  (`Content-Type: application/json`). Any other body is `415`, so a
  cross-site form cannot post one; the server sends no CORS headers, so a
  cross-origin JSON request fails its preflight.
- **Response.** `200 application/json`:
  `{"output": <the operation's output>, "warnings": [{"code", "message"}]}`.
- **Errors** are Problem Details, their status from the error's class: an
  input the operation's schema refuses is `400` naming each violation; a
  missing document is `404`; a conflict or a refusal is `409` — a `pre-write`
  or `validate` subscriber refusing the write (which then writes nothing), or
  `repo.discard` without `force`; anything else is `500`.
- **Session.** Every call is one top-level call over the server's own
  changeset — the one its mutations journal to and `x-rdm-changeset` names —
  so `repo.commit` and `repo.discard` land or drop the files HTTP clients
  staged, and no others. They take each file as a whole (see
  [Concurrent writers](#concurrent-writers)). Its actor is the request's, and,
  when the input's `project` is a string, it is given that project's workspace
  (see [Routes run host operations](#routes-run-host-operations)); an operation
  that reads a checkout fails as the host defines.
- **`x-rdm-staged`** is set from the operation's `mutates`, not from the
  method: a mutating operation's response carries it (under the staging-only
  default) and runs the mutation policy as a mutating resource route does; a
  read's never does. The host's plan-repo operations are all `mutates: false`
  — they read, or land or drop what is already staged.
- **Executable extensions.** Each trusted executable is one process for the
  server's life, shared by every request, started on first use, and started
  again after it crashed or was killed. Calls to one process wait their turn;
  a call to a built-in never waits on one (see `docs/extension-host.md` §
  "Executable extensions under a server").

### Policy

In order:

1. An operation the host does not register is `404`.
2. The host's own plan-repo operations (`repo.*`, `session.*`, `remote.*`)
   are served only as the allowlist below says. An explicit list, not an
   operation hint; one it does not name is `403`, and so are the ones that
   reach a remote unless the server runs with
   [`--allow-sync`](#syncing-with-a-remote).
3. An operation whose hints set `local` acts on the machine it runs on
   (`agent-config.emit`, `agent.*`, `config.set`, `worktree.*`, `verify.run`),
   so it is `403`, its detail naming the `rdm` command to run at the
   server's shell.
4. An operation above the request's [access level](#access-levels) is `403`,
   naming the level it needs, before its input is looked at: the one below for
   a plan-repo operation, else `write` for one that mutates (`commit` under
   `--autocommit`) and `read` for any other.
5. `project.update` with a `source_repo` that is not plainly a remote URL
   (`https`, `http`, `ssh` or `git` with a host, or `user@host:path`) is
   `403` and writes nothing: the server opens a project's local source
   repository, so only the operator, at the server's shell, may name one.
   That covers absolute, relative and `~` paths and `file:` URLs, whether or
   not they exist. A remote URL, `source_branch` and `clear_source` are
   served.
6. Every other operation runs.

Rules 3, 4 and 5 hold at every depth, not only for the operation named in the
request: an operation run through `/ops` or a route that calls
`project.update` or a `local` operation itself, built in or executable, is
refused the same way, `403`, and nothing is written
([Guarding calls](extension-host.md#guarding-calls)). Rule 2 needs no such
check, since the host runs its plan-repo operations only as a top-level
call. A write through the store port needs the level a write needs, whatever
the operation that makes it declares. The policy does not cover what a trusted
executable does with its own process: trusting one gives it the server user's
authority.

**`/ops` clients can read the configured source repository.** A call on a
project whose `source.repo` the operator set to a local directory is given
that repository, and operations answer with content from it: a
`review.comment` with `path` and `quote`, for one, reports the text around
each match of an ambiguous quote, for a `change/` review of commits that a
branch or tag leads to.
[The tour of a change](#the-tour-of-a-change) and its page show the changed
lines of any range, and the `citation.*` operations the comments of any commit.
Whoever may read from the server can read that repository's committed files, so
configure a local `source.repo` on a server only when its clients may.

A repository holds commits that no branch or tag leads to: a stash, which is
uncommitted work, untracked files included, and what a rebase or a deleted
branch left behind. **For a client of the server, those do not exist.** Every
operation that resolves a source revision for a client holds it to this rule,
whether the client named it or a document or the configuration did:

1. A revision is a branch, a tag, `HEAD` or another ref, or a commit ID, long or
   short, followed by nothing but `~`, `^` and digits: `main~2`, `v1^2`. Any
   other expression is refused, `400`, whatever the repository holds: `^{…}`,
   `:/…`, `<rev>:<path>`, `@{…}`, `a..b`.
2. The ref or the ID has to be, or be behind, a branch, a remote-tracking
   branch, a tag or `HEAD`. If it is not, the answer is the one for a revision
   that is not there, `404`, in the same words.

Both parts are there because an answer tells something by being different. git
finds `stash^{/text}` by what a commit's message says, so a client that could
tell a match from a miss could spell the message out, letter by letter; and a
status of its own for a hidden commit would confirm its ID the same way. How long
an answer takes is not evened out.

| Operation | What names the revision |
|---|---|
| `tour.show` and [its page](#the-tour-of-a-change) | `base`, `head`; without `base`, the project's source branch |
| `citation.list`, `citation.from`, `citation.to` | `at` |
| `guidance.list`, `guidance.show` | `at`, `base`, `head`, and the review of `at_review`; without any, the project's source branch |
| `review.start` | the commit of `on: change/<rev>`, `base`; without `base`, the project's source branch |
| `review.comment` with `quote` or `intended_path` | the change the review is of, head and base |
| `review.add-comment` with `anchor` or `intended_path`, `review.edit-comment` with an `anchor`, and [their routes](#review-comments) | the same |
| `review.update`, `review.edit-comment` and its route | `applied_commit`, looked for in the source repository; what is not found is `400` here |
| `link.annotations`, `link.backlinks` and [the annotations page](#code-location-annotations) | the revision of an `rdm:src` reference |
| the same | the revisions of the links and review comments they compare with the reference. One that is not there does not refuse the call: its link is not at a commit that was asked for, and where only the text at it could tell whether the link is about the heading or the lines asked for, the link is listed |

A project's source branch that is not there is refused in each operation's own
words and with its own status, which are the same for a hidden commit. It has to
be a name: a value that is another expression, such as `main@{upstream}` or
`main^{commit}`, works at the command line, but a server answers `400`, as if the
client had written it. The message does not say that the value is the project's
setting. `rdm project update <project> --source-branch <branch>` changes it.

A client that misses a commit it knows of needs a branch made at it, in the
source repository. A review of such a commit can still be read, submitted and
commented on as a whole. The command line takes every form of revision, and
there only the tour and the citation commands refuse these commits, saying so.

A refusal is `403`, and its detail names the command to run at the server's
shell instead. The plan-repo allowlist:

| Operation | Level | Over HTTP | Why |
|---|---|---|---|
| `repo.status` | `read` | allowed, reporting sync against the plan repo's `remote.default` as `rdm status` does; `fetch: true` is `403` | read-only; to fetch, call `remote.fetch`, which takes another level |
| `repo.commit` | `commit` | allowed for the server's own changeset; `all` or `changeset` is `403`, and so is any commit while a merge is in progress | landing what HTTP clients staged is what `--autocommit` already does; another session's changeset, or the whole tree, is the operator's call at a shell, and a commit ends the merge in progress, which the operator finishes with `rdm resolve <file>` |
| `repo.discard` | `commit` | allowed for the server's own changeset with `force: true`; `all` is `403`, and so is any discard while a merge is in progress | the clients that staged it may drop it; `all` destroys every session's work, and a discard aborts the merge in progress, which is the operator's (the server never starts one), with every resolution made in the tree |
| `repo.conflicts`, `session.id`, `session.journal`, `session.list` | `read` | allowed | read-only |
| `repo.resolve` | | `403` | completes or edits a merge the operator is running in the working tree |
| `session.adopt`, `session.discard`, `session.gc` | | `403` | they re-point or delete changeset state that CLI sessions own |
| `remote.list`, `remote.fetch`, `remote.pull`, `remote.push` | `sync` | allowed with `--allow-sync`, else `403`; a push with `force: true` is always `403` | they run git over the network with the operator's credentials, and exchange the plan repo with others, so the operator turns them on: see [Syncing with a remote](#syncing-with-a-remote). A forced push drops what others pushed |
| `remote.add`, `remote.remove` | | `403` | which remotes there are is the operator's: whoever could add one could push the plan repo to it |

A build without the `git` feature registers no plan-repo operation, so each
is `404` there.

## Documents: `/projects/:project/docs`

Every kind of document the host registers — `roadmap`, `phase`, `task`,
`plan`, `review`, `run`, and any other a built-in declares — is readable
through the kernel's `doc.list`, `doc.get`, `doc.history` and `edge.list`
operations:

- `GET /projects/:project/docs` lists the kinds, each linking its collection.
- `GET /projects/:project/docs/:kind` lists the kind's documents (`doc.list`).
- `GET /projects/:project/docs/:kind/:id` shows one (`doc.get`). The id may
  hold slashes: a phase is `/projects/:project/docs/phase/<roadmap>/<stem>`.
  `?at=<revision>` reads the document as it was at that revision.
- `GET /projects/:project/docs/:kind/:id?view=history` lists the commits that
  changed it, each with its diff (`doc.history`): [its
  history](#a-documents-history).

Each answers in three representations:

- **`application/json`**: the operation's output as it is — for one document
  `{kind, id, path, tags, entries: [{key, text, value}], body}`, for a list an
  array of those.
- **`application/hal+json`**: that, with `_links`: `self`, `project` (the kind
  index), `collection` (the kind's list), `canonical` (the page an extension
  contributes for this document, if one does), `rdm:link` (one per link the
  document holds: a document's canonical page, or a code location's or
  commit's annotations page), `rdm:backlink` (one per document linking
  it, at its canonical page) and `rdm:history` (its history, when the plan
  repo has one). A list
  embeds each document under `_embedded.docs`, each with its `self` link.
- **`text/html`**: a generic page — the title (the kind's title field's
  `value`, else the id), a frontmatter table (each entry's `value`, else its
  source text), the rendered body, a "Referenced by" list, a link to its
  history when the plan repo has one and, when an extension contributes a page
  for the document, a link to that.
  Every `rdm:` document link in the body links its target's canonical page.

A document's **canonical page** is the one an extension contributes for its
kind, else its page here. `web` contributes those of a roadmap, a phase and
a task, and of a source location; another extension may contribute those of
other kinds, and every page then links to them. With no page contributed for
source locations, a link to one is shown without a link to its annotations.

An unregistered kind, or a document that does not exist (now, or at the
revision asked for), is `404` Problem Details; so is a revision asked for over
a plan root without history.

So the project pages link a document no extension has a page for — a plan, a
review or a run record — to its generic page.

### A document's history

`GET /projects/:project/docs/:kind/:id?view=history` lists the commits that
changed a document of any kind, newest first, each with the change it made to
the document's text. It is a view of the document's own address, not a path
below it, because `<id>/history` is the id of a phase named `history`.

- **`application/json`**: the output of
  [`doc.history`](extension-host.md#the-kernels-operations):

  ```json
  {
    "kind": "phase", "id": "r/one",
    "path": "projects/p/roadmaps/r/one.md",
    "uncommitted": false,
    "revisions": [
      { "sha": "…", "committed_at": "2026-03-02T04:30:00Z", "summary": "…",
        "path": "projects/p/roadmaps/r/one.md",
        "diff": "@@ -1,4 +1,4 @@\n…" }
    ],
    "next": null
  }
  ```

- **`application/hal+json`**: that, with `_links`: `self`, `collection` (the
  kind's list), `rdm:document` (the document, when it still exists),
  `rdm:revision` (the document at each revision that has a page, titled with
  the revision's SHA) and `next`.
- **`text/html`**: a page of the same, each revision linking to the document's
  generic page at that revision.

What an entry says:

- `diff` is a unified diff against the next older entry, without a file
  header; the oldest entry adds the whole document. A merge is listed when it
  changed the document against every parent.
- Archiving a document, or bringing it back, is an entry with `moved_from` and
  usually no change of text. Renames are not followed: the list begins at the
  rename.
- An entry without `path` is the commit that deleted the document. A deleted
  document still has its history, though its own page is `404`.
- `problem` says why the document cannot be read as a commit left it. Such an
  entry has its diff and no page.
- `uncommitted` says that the document now is not what was committed last. The
  edit itself is not listed.

A page holds at most 20 revisions, fewer when their diffs pass 1 MiB; no diff
is cut. `next`, and the page's "Older revisions" link, lead to the older ones:
the same address with `&before=<sha>`.

`before` with a commit that is not one of the document's, `before` without
`view=history`, `at` together with it, and any other `view` are `400`. A
document that neither exists nor ever did is `404`. So is every history over a
plan root that is no git repository or has no commit yet, and then no page or
resource links to one.

## Request-forgery check

One router layer guards every route, before any handler runs. It makes two
checks, and refuses with `403` problem details, whatever the `Accept` header:

- **`Host`.** While the server is bound to loopback (the default), a request of
  any method to any path, `/healthz` and assets included, is `403` unless every
  host it names is accepted, which defeats DNS rebinding. Accepted are
  `localhost`, a loopback address (`127.0.0.0/8` or `[::1]`) and each
  [allowed host](#allowed-hosts), on any port. A request that names no host is
  refused too. Binding `rdm serve --bind` to a non-loopback address turns this
  check off: it is the operator opting into network exposure, without any
  check of who is calling.
- **Cross-site writes.** Whatever the bind address, a request with an unsafe
  method (anything but `GET`, `HEAD` and `OPTIONS`) that does not declare a
  JSON body is `403` when it is cross-site: its `Sec-Fetch-Site` is
  present and neither `same-origin` nor `none`, or, without that header, its
  `Origin` is present and names another host than the `Host` header
  (`Origin: null` included). A request with neither header (`curl`, a script)
  is not a browser's, and passes. Only a single `Content-Type` of
  `application/json` or `…+json` declares one. It needs no such check: a
  cross-origin JSON request is preflighted, and the server answers no
  preflight. Every other type is refused, because a browser sends many without
  a preflight — a form's, `text/plain`, none at all, a link's `ping` or a
  content security policy's report — and so is one the server cannot read.

### Allowed hosts

A proxy on the same machine may pass on the hostname it is reached by, instead
of the server's own. Name that hostname when starting the server:

```bash
rdm serve --port 8400 --allowed-host devbox.example.ts.net   # behind a proxy to 127.0.0.1:8400
```

- Reads and writes naming the host are then answered, on any port. A subdomain
  is another host, and there are no wildcards.
- Only the `Host` check is lifted. A cross-site form post to the host is still
  refused, one from a page on another allowed host included.
- It restricts nothing on a non-loopback bind, where the `Host` check does not
  run; the server warns so at start.
- Allowed hosts come from `--allowed-host` and `RDM_SERVER_ALLOWED_HOSTS` only,
  never from the plan repo's `rdm.toml`, where a pull could widen access.

## Access levels

By default the server asks nobody who they are: every request that passes the
[request-forgery check](#request-forgery-check) may read, write and commit, and
with [`--allow-sync`](#syncing-with-a-remote) also sync. Behind a proxy that
knows its users, such as [Tailscale Serve](https://tailscale.com/kb/1312/serve)
or [Cloudflare Access](#behind-cloudflare-access), it can give each user a level
instead, and an [authorization hook](#authorization-hook) can decide about each
request. Each level includes the ones before it:

| Level | Allows |
|---|---|
| `read` | every page, resource, asset and document, `GET /ops`, and every operation that changes nothing |
| `write` | staging changes: every route and operation that writes |
| `commit` | `repo.commit` and `repo.discard`, which land or drop what every client staged |
| `sync` | `remote.list`, `remote.fetch`, `remote.pull` and `remote.push`, on a server that runs with [`--allow-sync`](#syncing-with-a-remote); on any other the same as `commit` |

- **What a request does decides, not its method.** A route that says it only
  reads and then writes is refused like any other, with nothing staged.
- **Under `--autocommit` a write needs `commit`**, because it is committed at
  once. A user with only `write` can only read there.
- **A request without the level it needs is `403`**, naming that level. One that
  has not even `read` is refused everywhere, alike for what exists and what does
  not.
- **`GET /healthz` alone needs no level.** It says that a server runs, and
  nothing else.
- **The web pages** offer to commit, discard, fetch, pull and push only to a
  request that may.
  Forms that edit stay, and show the refusal.
- **The user the proxy or the hook names is the actor** of every call the
  request makes, and `X-Rdm-Actor` is ignored. If the hook names none, there is
  no actor. A review's `author` is a field of the document:
  it is still what the client or the form gives.

### Access settings

Each setting is its flag, else its environment variable, else what your own
configuration, `~/.config/rdm/config.toml`, has under `[server.access]`:

| Flag | Variable | `[server.access]` | |
|---|---|---|---|
| `--access-user-header <NAME>` | `RDM_SERVER_ACCESS_USER_HEADER` | `user_header` | the header that names the user; turns access levels on |
| `--access-capability-header <NAME>` | `RDM_SERVER_ACCESS_CAPABILITY_HEADER` | `capability_header` | the header with what the user was granted |
| `--access-capability <NAME>` | `RDM_SERVER_ACCESS_CAPABILITY` | `capability` | the capability in it that holds the level |
| `--access-level <LEVEL>` | `RDM_SERVER_ACCESS_LEVEL` | `level` | one level for every named user, instead of a capability |
| `--access-cloudflare` | `RDM_SERVER_ACCESS_CLOUDFLARE`, `1` or `0` | `cloudflare`, `true` or `false` | take the user from [Cloudflare Access's token](#behind-cloudflare-access); turns access levels on |
| `--access-hook <URL>` | `RDM_SERVER_ACCESS_HOOK` | `hook` | ask the [authorization hook](#authorization-hook) at this URL; turns access levels on |
| `--access-hook-headers <NAMES>` | `RDM_SERVER_ACCESS_HOOK_HEADERS` | `hook_headers` | the headers of a request that the hook is sent, with commas between them |
| `--access-hook-timeout <SECONDS>` | `RDM_SERVER_ACCESS_HOOK_TIMEOUT` | `hook_timeout`, a number | how long the hook has for each answer, from 1 to 60; 5 when none is given |

- The user comes from one place. Give one of these, and nothing else:

  | The user is named by | Set | What a user may do |
  |---|---|---|
  | a proxy's header | the user header, the capability and its header | the level the capability holds |
  | a proxy's header | the user header and a level | that level |
  | Cloudflare Access's token | `cloudflare` and a level | that level |
  | the authorization hook | the hook and its headers, and its timeout if you like | what the hook allows |

- Any other combination stops the start, wherever its parts were given, as does a
  header, level, capability, URL or timeout that is not valid and a variable that
  is set but blank. No mistake here leaves the server open. A `cloudflare` that is off counts
  as not given.
- The server says at start what it goes by. Check that line after a change.
- The plan repo's `rdm.toml` cannot set any of this, since a pull could widen
  access. The server warns about a setting it finds there, and ignores it.
- For a service, prefer the flags. A service started without `HOME` does not
  find your configuration, and then has no settings.

### Behind Tailscale Serve

[Running the server](guides/running-the-server.md#sharing-it-over-tailscale-serve) goes
through this setup step by step.

Grant the level in the tailnet policy, under a capability named after a domain
of yours:

```json
{
  "src": ["group:dev"],
  "dst": ["tag:rdm"],
  "ip":  ["tcp:443"],
  "app": { "example.com/cap/rdm": [ { "level": "write" } ] }
}
```

Then, on the machine the server runs on (`--accept-app-caps` needs Tailscale
1.92 or later):

```bash
rdm serve --port 8400 \
  --allowed-host devbox.example.ts.net \
  --access-user-header Tailscale-User-Login \
  --access-capability-header Tailscale-App-Capabilities \
  --access-capability example.com/cap/rdm
tailscale serve --bg --accept-app-caps=example.com/cap/rdm 8400
```

To give everybody on the tailnet the same level, use `--access-level read` in
place of the two capability flags, and leave out `--accept-app-caps`.

What the server makes of the headers, with a capability:

| The request has | It gets |
|---|---|
| a user, and one entry or more of the capability | the highest level of the entries |
| a user, but no such capability, or no permissions header | no access |
| no user header, as from a tagged device or through Tailscale Funnel | no access, whatever it was granted |
| a header twice, blank, too long (1 KiB for the user, 16 KiB for the capabilities), not visible ASCII, or in an encoding other than RFC 2047's `Q` over UTF-8 | no access |
| capabilities that are no JSON object, or an entry of the capability without one of the four levels, beside whatever other entry | no access |

For the last two the server also prints a `WARN:` line that names the header and
what is wrong with it, not its value: look there when a grant does not work.

### Behind Cloudflare Access

[Running the server](guides/running-the-server.md#sharing-it-over-cloudflare-tunnel) goes
through this setup step by step. It follows Cloudflare's documentation and **has
not been tried against a real tunnel**.

With `--access-cloudflare --access-level <LEVEL>` the server reads the header
`Cf-Access-Jwt-Assertion`, in which Cloudflare Access passes a JSON Web Token.
The user is the token's `email`, and has the level given.

**The server does not validate the token.** It does not look at its signature, or
at `exp`, `iss`, `aud` or any claim but `email`. `cloudflared` must do that before
it passes a request on, with `access.required` in the tunnel's `originRequest`, or
**Protect with Access** in the dashboard. Without it, whoever gets a request
through the tunnel can claim any email address.

| The token | The request |
|---|---|
| has an `email` | is that user's, with the level given |
| is absent | is refused |
| has no `email`, as that of a Cloudflare service token | is refused |
| is there twice, blank, longer than 16 KiB, or not three base64url parts with a JSON object as the second | is refused |
| has an `email` that is no text, blank, longer than 256 bytes, holds a control character or line break, or is there twice | is refused |

For the last two the server also prints a `WARN:` line that says what is wrong,
without the token.

`--access-capability` and its header do not go with it. Cloudflare sets no such
header, so a client could send one and choose its own level.

### Authorization hook

With `--access-hook <URL> --access-hook-headers <NAMES>` the server asks an HTTP
service of yours about each request, before it runs anything.
[Running the server](guides/running-the-server.md#asking-a-service-of-your-own) says when
to use one.

```bash
rdm serve --port 8400 \
  --access-hook http://127.0.0.1:9000/authorize \
  --access-hook-headers Authorization
```

**The question** is a `POST` to the URL:

```http
POST /authorize HTTP/1.1
Content-Type: application/json
Accept: application/json
Authorization: Bearer eyJhbGciOi...

{"level": "write", "operation": "web.task-update"}
```

- Each header you named is there as the request had it, under the same name. One
  the request lacks is left out, and the hook is still asked, so it can let
  anonymous requests read. A request that has one twice is refused, and the hook
  is not asked.
- `level` is the [level](#access-levels) the request needs, and `operation` is
  what it runs:

  | The request | `level` | `operation` |
  |---|---|---|
  | `POST /ops/<name>` of an operation that is served | what the [policy of `/ops`](#policy) says | its name, such as `task.update` |
  | a web page or another route of an extension | `write` if it writes, else `read` | the route's own, such as `web.task-update` for `PATCH /projects/:project/tasks/:task` |
  | anything else: `GET /ops`, a document, an asset, a path or an operation that does not exist or is not served | `read` | `null` |

  The web pages' operations are named `web.*`, and are not those of `/ops`, even
  where they do the same. Under `--autocommit` a write is asked as `commit`.
- **For a web page there are up to two more questions**, at the same time, once
  the page itself is allowed: `commit`, and `sync` on a server with
  [`--allow-sync`](#syncing-with-a-remote), each with `operation` `null`. They
  only decide which buttons the page shows. Whoever presses one makes a request
  of its own, which is asked about as any other.
- A later version may add properties to the question. Ignore those you do not
  know.

**The answer** is `200` with a JSON object of `allow` and, if you like, `user`:

| The hook answers | The request |
|---|---|
| `200` and `{"allow": true}` | runs, without an actor |
| `200` and `{"allow": true, "user": "ed@example.com"}` | runs, with that user as the actor |
| `200` and `{"allow": false}`, or `401` or `403` with whatever body | is refused |
| any other status, a redirect included; a body longer than 4 KiB; anything but that JSON, with an unknown or repeated property too; a `user` that is blank, longer than 256 bytes, or holds a control character or line break | is refused |
| nothing complete within the timeout, or cannot be reached | is refused |

- A refusal is a `403`. Nothing was read, run or written.
- For the last two rows the server also prints a `WARN:` line that says what was
  wrong, without what the hook was sent or said. **While the hook is down, nobody
  gets in.**
- An allowed request may do what it was asked about, and no more: an operation
  that says it only reads and then writes is refused.
- **Never answer with a credential as `user`.** It is stored and shown.

What to know when you write one:

- **It is asked about every request**, those for a page's scripts and styles
  included. Nothing is kept, so a permission that you take away is gone at the
  next request. Keep it quick.
- **Allow the levels below a level too.** Somebody who may `write` but not `read`
  sees no page to write from.
- **It runs on the same machine.** The URL is `http://` with `localhost` or a
  loopback address, since the hook is sent credentials. To ask a service elsewhere,
  or over TLS, run a small one here that does. Redirects are not followed, and the
  proxies in `HTTP_PROXY` and similar variables are not used.
- Any header can be sent, but for those that HTTP, browsers or rdm use themselves,
  such as `Host`, `Origin`, `Content-Type`, `Sec-*` and `X-Rdm-*`.
- **If its URL holds a secret**, in the path or the query, give it in your
  configuration or the variable: other users of the machine can see a program's
  arguments. rdm shows only the scheme, host and port, in `rdm config get` too.

`GET /healthz` is answered without the hook, and a request that the checks for its
[host](#allowed-hosts) or for [forgery](#request-forgery-check) refuse never reaches
it.

The server starts with a hook on any `--bind`, not only on loopback. On another
address the headers must prove who is calling by themselves, as a token does and a
plain user name does not. They also cross that network unencrypted, unless
something in front of the server adds TLS.

### Who can still get in

A proxy's headers, Cloudflare's token included, are only as good as the way to
the server. What an [authorization hook](#authorization-hook) lets in is up to the
hook. The first three of these are about the headers of a proxy:

- **Only the proxy may reach the server.** It believes the headers only while it
  is bound to loopback, and does not start on any other `--bind` with them.
- **Every program on the server's machine can write the headers itself**, under
  any user of that machine, and then has whatever access it claims. Access
  levels separate the users of the proxy, not those of the machine.
- **The proxy must remove these headers from what clients send**, as Tailscale
  Serve does. Behind one that passes them on, anybody can be anybody. Behind
  Cloudflare it is `cloudflared`'s validation that catches a forged token.
- **Do not expose the server publicly**, through Tailscale Funnel or otherwise,
  except behind a Cloudflare Access application that covers its whole hostname.
  rdm limits what a known user may do; it is not made to face strangers.
- **A trusted executable extension runs as the server's user**, whoever the
  request is from. What it does through rdm is held to the request's level;
  what it does by itself is not.

## Syncing with a remote

```bash
rdm serve --port 8400 --allow-sync
```

The server then fetches, pulls and pushes the git remotes the plan repo already
has. Without the flag it never reaches the network, and each of these is `403`:

| Operation | Does |
|---|---|
| `remote.list` | lists the configured remotes, their URLs without credentials |
| `remote.fetch` | asks the remote what it has; changes no document |
| `remote.pull` | fetches, then brings the remote's commits into the plan repo |
| `remote.push` | sends the current branch's commits to the branch of the same name |

Each takes the name of a configured remote as `name`, else uses the plan repo's
`remote.default`. Never served, whatever is set: `remote.add`, `remote.remove`
and a push with `force: true`. A URL or a path is no name.

| Flag | Variable | Your configuration | |
|---|---|---|---|
| `--allow-sync` | `RDM_SERVER_ALLOW_SYNC` | `server.allow_sync` | `1` or `true`, `0` or `false` |
| `--sync-timeout <SECONDS>` | `RDM_SERVER_SYNC_TIMEOUT` | `server.sync_timeout` | from 1 to 3600; 45 when none is given |

A flag wins over the variable, and that over your configuration. A value that
is none of these, a blank variable included, stops the start. The plan repo's
`rdm.toml` cannot turn it on or change the limit: the server warns about what it
finds there, and ignores it.

- **Who may.** With [access levels](#access-levels), a request with the `sync`
  level. Without them, every request, on whatever address the server is bound
  to. The server says so when it starts.
- **Whose credentials.** git runs as the user the server runs as, with that
  user's configuration, ssh agent and credential helpers. Nobody can be asked for
  a password, a passphrase or a new host key, so a remote that needs one fails:
  run the `rdm remote` command the answer names once at a shell of that machine,
  as that user.
- **How long.** The request is answered when git is done. git is stopped after
  the limit, and when the server shuts down. The remote may have taken a push
  that was stopped: fetch to see whether it did. If the client goes away first,
  the sync still finishes. A pull can also
  [wait for whoever holds the plan repo](session-identity.md#when-a-write-or-a-commit-is-refused);
  behind a proxy that gives up earlier, read the state again rather than assume
  that nothing happened.
- **One at a time**, those run at a shell included: another is `409` at once.
  Everything else is answered meanwhile, saves and commits too. They wait only
  while a pull is applied ([Concurrent writers](#concurrent-writers)).
- **What it answers.** `remote.fetch`, `remote.pull` and `remote.push` return
  `sync`: the branch, and how many commits it is `ahead` of and `behind` the
  remote's as of now; `null` when that is not known.

**A pull changes everything it brings, or nothing.** It keeps uncommitted work,
whoever's it is, in files it does not touch. These stop it, with nothing changed:

| What | Answer |
|---|---|
| Both sides changed a document in ways that do not merge | `200` with `changed: false`, `conflict: true`, `merge_started: false`, and the documents in `conflicted`, each with its `path`, and its `kind`, `id` and `project` when it is one |
| An uncommitted change to a file the pull changes | `409` naming every such document |
| A merge or a rebase in progress, no branch checked out, no such branch on the remote, or no commit in common | `409` |
| A symbolic link, a submodule or an unsafe name among the pulled files, or a file that becomes a directory | `409` naming it; `git pull` at a shell can take it |

**So read `conflict`, not only the status.** To resolve a conflict, run `rdm
remote pull` at the server's shell, which leaves the merge in the working tree
once everything is committed, and then `rdm resolve <file>`.

A push the remote refuses is `409` with the remote's reason, most often that it
has commits to pull first. A remote that cannot be reached, fails or takes too
long is `502`.

**On the web pages.** Every page that can have the
[banner of uncommitted files](#committing-and-discarding-from-the-web-pages) has
a line below it that says how many commits the plan repo is ahead of and behind
its default remote, as of the last fetch. Showing it asks the remote nothing.
For a request that may sync it has three buttons, **Fetch**, **Pull** and
**Push**, which act on the remote it names and need JavaScript. The rest of the
page works while one runs. After a pull that changed something the page reloads,
unless something was typed in it: it then asks to copy that and to reload before
saving, since saving from an old page puts old text back. When no answer comes,
it says that the operation may have happened. Without `--allow-sync`, or without
a git repository, pages say nothing of a remote.

**No credential is shown.** User names, passwords, queries and fragments of the
configured URLs are cut from every answer and every line of the server's log,
git's own messages included. The arguments of the running git can be seen by
other programs of the machine.

**What a pull can change.** Documents, and the plan repo's `rdm.toml`: its
default remote among those configured, its quick filters, its gates. Not the
settings of this section or of [access levels](#access-levels), nor which
extensions run, nor the remotes. A pulled project may name a local `source.repo`,
which no request may set, and the server then answers with content of that
directory. **Whoever can push to the remote is therefore trusted like somebody
who writes to the plan repo at the shell.**

## Review comments

`POST /projects/:project/reviews/:review_id/comments` adds a comment to a draft
review. Its JSON body takes `body` (required), `doc`, and one way of anchoring:
a text-quote `anchor` mapping, an anchorless `anchor_state` (plus
`intended_path` on a `change/` review), or `line`.

On a `change/` review, `document` records the plan-repo document a comment is
about — `phase/<roadmap>/<stem-or-number>`, `task/<slug>`, `plan/<slug>` or
`roadmap/<slug>`, the grammar of `rdm review comment --document` — for a
finding about a plan-repo document rather than a source file. The
comment is stored whole-document; the response carries its `document` as
`rdm:<kind>/<id>` and gives it a `plan-item` `target` linking that document.
Every review response also carries the review-level `anchors_degraded` count.

| Request | Status |
|---------|--------|
| `anchor` or `intended_path` on a review of a commit that no branch or tag leads to (here or on `PATCH …/comments/:id`, which takes no `intended_path`) | `404` ([why](#policy)) |
| `applied_commit` that is not found, or that no branch or tag of the source repository leads to (`PATCH …/comments/:id`) | `400` |
| `document` that is not an item reference | `400` |
| `document` naming a roadmap, phase, task or plan that does not exist | `404` |
| `document` on a review that is not a `change/` review, alongside `anchor`, `line`, `intended_path` or a lost-anchor `anchor_state`, or naming a `change/` reference | `400` |

`line` is `"N"` or `"N-M"`, the grammar of `rdm review comment --line`: 1-based
lines of the document body as it was at the review's `created_commit` (see
[`file-formats.md`](file-formats.md#anchors)). rdm captures the lines' text as
the stored `line-range` anchor's `snippet`; the request never supplies it.

| Request | Status |
|---------|--------|
| Malformed `line` (`0`, `5-3`, non-numeric) | `400` |
| A range past the end of the document at `created_commit` | `400` |
| `line` with `anchor` or `anchor_state`, or on a `change/` review | `400` |
| A hand-built `line-range` `anchor` (here or on `PATCH …/comments/:id`) | `400`, pointing at `line` |

## Review list filters

`GET /projects/:project/reviews` lists reviews newest first and takes the same
filters as `rdm review list`, combined as an AND:

| Query parameter | Keeps only reviews |
|-----------------|--------------------|
| `on` | of this target (`roadmap/<slug>`, `phase/<roadmap>/<stem-or-number>`, `task/<slug>`, `plan/<slug>`, `change/<sha>`) |
| `state` | in this state (`draft`, `submitted`, `addressed`, `dismissed`) |
| `verdict` | with this verdict (`approve`, `request-changes`, `comment`) |
| `author` | by this author |
| `open_comments` | when `true`, holding at least one open comment — one that is neither `addressed` nor `wont-fix`. Absent or `false` filters nothing |

The list items are metadata only and carry no `comments` array; fetch a review
to read which of its comments are open.

## Recorded guidance

A review that recorded the project [guidance](guidance.md) it was judged by
reports it on every review response as
`guidance: { "revision": "<sha>", "documents": ["<path>", …] }`; the key is
absent when none was recorded. It is recorded with
`rdm review start --guidance` or the `guidance` input of `POST /ops/review.start`;
`POST /projects/:project/reviews` does not take it.

## Follow-up reviews

A change review that follows an earlier one (started with
`rdm review start --follows <id>`, see
[`change-reviews.md`](change-reviews.md#follow-up-reviews---follows)) reports
it on every review response:

| Where | What |
|-------|------|
| `follows` | the followed review's id; absent on a review that follows nothing |
| `target.base`, `base_link` | the followed review's head, which is where the follow-up's range starts |
| `_links.follows` (HAL) | the followed review's resource, `/projects/:project/reviews/:id`; absent when `follows` is |
| `rechecked` | the gating comments of earlier reviews that this one checked again, each as `rdm:review/<id>#c<n>`; absent when there is none |

A comment marked [gating](change-reviews.md#gating-comments---gating---rechecked)
carries `gating: true`; the key is absent on every other comment.

`POST /projects/:project/reviews` does not accept `follows` (it accepts
neither `base` nor `implements`, and has no source checkout to prove ancestry
against). A follow-up is started with the CLI.

## Code-location annotations

`GET /projects/:project/annotations?target=<reference>` is the web UI's reverse
lookup from code: the documents and review comments that annotate a commit or a
source path. `target` takes exactly what `rdm backlinks` takes for a source-side
target — `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`,
`rdm:src/<path>.md[@<rev>]#<heading>` or `rdm:src@<sha>`, the `rdm:`
prefix optional, percent-encoded in the query. The grammar and matching rules
are core's: see [`link-grammar.md` § "Reverse lookup from a code
location"](link-grammar.md#reverse-lookup-from-a-code-location).

**It returns annotations, never file contents.** Each annotation links *out* to
the code at its pinned revision instead. The route that does show source text is
[the tour of a change](#the-tour-of-a-change). None serves blame or
highlighting.

The HAL+JSON representation:

| Key | Meaning |
|-----|---------|
| `target` | the queried location (`src/<path>…` or `src@<sha>`) |
| `source_verification_skipped` | present only when no source repository was read: why |
| `_embedded.annotations` | the `rdm backlinks <target> --format json` entries, verbatim and in the same order; **absent** (not `[]`) when no source was read |
| `_links.rdm:backlink` | one link per distinct annotating document (its detail page; a change review's is the page of the item its plan implements) |
| `_links.rdm:code` | one link per entry with a navigable forge permalink, titled with the entry's `link` |

The HTML representation lists each annotation with its pinned permalink, its
level (`range`/`heading`/`file`/`commit`), where it was found (a body link, a
`[head]`/`[base]`/`[applied_commit]` field, or a comment's anchor), and why a
comment is coarser than an intact anchor — a deliberate whole-document comment
is labelled differently from a lost anchor, and both differently from a legacy
comment whose reason was never recorded. A "Referenced by" section lists the
distinct annotating documents, and on a path query "any revision" / "whole file"
links widen a pinned query.

Every rendered `rdm:src/…` or `rdm:src@…` link on a detail page is followed by
an `annotations` link to this resource, pinned to the location the link
resolves to (its own `@rev`, else the containing phase's or task's stamped
commit). A review comment's `applied_commit` renders the same way when it
was recorded in the source repository (`applied_commit_repo: source`). Item
resources advertise the same entry points as `_links.rdm:annotations`, one per
distinct code or commit link in the body.

| Status | When |
|--------|------|
| `200` | the annotations, or — with no readable source repository — the fail-open note and no list |
| `400` | `target` missing or empty, not a source-side reference (e.g. `task/x`), or malformed; or its revision is an expression a client may not use ([which](#policy)); or the path is a directory or a submodule |
| `404` | the revision does not resolve in the source repository, or no branch or tag leads to it ([why](#policy)), or the path does not exist there, or nothing annotates the queried heading and the file does not have it there. The `annotations` link of a commit that was since rebased away gets this answer |

**No source repository fails open.** The server reads only a project's
configured local `source.repo` (never its own working directory or the plan
repo); without one the response is still `200`, carrying the note in
`source_verification_skipped` (HAL) or a notice (HTML).

**Beside a local checkout.** The web UI normally runs on the same machine as a
local checkout, and there the annotations page works fully: the server reads
annotations from the local `source.repo` and shows each entry's pinned
`path@rev`, which is enough to open the file locally (an editor integration is
the natural place to jump to the line). A permalink is navigable only when
`source.repo` is an `http(s)` URL; a local path renders as a non-navigable
`path@rev` span, and a project cannot yet name both a local checkout and a
forge URL. Clickable forge links matter only when the web UI is served away
from the code (e.g. a shared host); they are the follow-up task
`source-repo-web-url-separate-from-local-checkout`.

## The tour of a change

`GET /x/citations/projects/:project/tour?base=<rev>&head=<rev>` shows a change of
the project's source repository in the order of the document sections its code
cites: [`tours.md`](tours.md) says what is in it. It is the built-in `citations`
extension's, and a build without the `ext-citations` feature answers `404`.

`application/json` is the document `rdm tour --format json` prints for the same
range, and `POST /ops/tour.show` returns it too. `text/html` is the page. With
neither revision, the page is a form that asks for them, and JSON is the tour of
the source's `HEAD`.

**It serves source text.** The tour holds the changed lines of any committed
range the client names. That includes the whole text of every file the range
adds or deletes, and an early enough `base` adds nearly all of them. The page and
`tour.show` need the [level](#access-levels) `read`, as everything does that
changes nothing. So treat it as [`/ops`](#policy): whoever may read from the
server can read the committed files of the configured `source.repo`.

**Its size is limited, and the memory to make it is not as a whole.** The detail
has a limit, and so have the headings that are held of the documents and the
names in each list, which says how many it leaves out. The list of files of both
revisions has none, nor has a single large file or the number of requests at
once.
[`tours.md`](tours.md#bounds) says what a large change leaves out, and what a
repository made to be costly can make the server hold.

**It serves only what a branch or tag leads to.** A revision has to be in the
history of a branch, a remote-tracking branch, a tag or the source's `HEAD`.
Any other commit is answered as one that is not there, though the repository
holds it: one behind a stash, whose uncommitted work would be served, and one
that a rebase or a deleted branch left behind. [The policy](#policy) says how a
revision may be written.

| Status | When |
|--------|------|
| `200` | the tour, or the form |
| `400` | a revision is an expression a client may not use |
| `404` | the project does not exist, or a revision does not resolve, or no branch or tag leads to it |
| `409` | the project has no source repository the server can read; or no `base` was given, and there is no default branch or no common commit to start from |

A refused page is the form with the reason.

## Mutations Are Staged, Not Committed

A running server is **one session**, and every write it makes is attributed to
that session's changeset. By default the server **stages** mutations to disk and
commits nothing — a `POST` or `PATCH` that returns `201`/`200` has written the
markdown file, but has created no git commit. Landing them is a separate,
explicit step.

That default is deliberately loud on three surfaces rather than one, because a
boot-time warning on a server that has been up for a week is indistinguishable
from no warning at all:

- a `WARN` line on stderr at boot,
- a `WARN` line on stderr for **each** mutation, and
- response headers.

### Response headers

| Header | Set on | Meaning |
|--------|--------|---------|
| `x-rdm-changeset` | every response but `/healthz`'s and the refusals of the checks in front of every route, when the server resolved a changeset id | The changeset this server's mutations belong to. Pass it to `rdm commit --changeset <id>` to land them. |
| `x-rdm-staged` | mutating responses only — a route's answer when the request wrote something, or a mutating operation's answer at `/ops/:name` — and only under the staging-only default | The plain-ASCII warning text: `WARN: mutation staged, NOT committed. Changeset '<id>'. Reconcile with: rdm commit --changeset <id>` |

Under `--autocommit` the write did reach a commit, so `x-rdm-staged` is absent —
its presence is exactly the signal that something is pending.

### Reconciling

The named recovery command is the one carried in `x-rdm-staged`:

```bash
rdm commit --changeset <id>     # land what the server staged
rdm session list                # find the id if you did not capture a header
```

An HTTP client can land them itself: `POST /ops/repo.commit` with
`{"message": "…"}` commits the server's own changeset, scoped (see
[Operations](#operations-ops)).

### Committing and discarding from the web pages

While the server's changeset has uncommitted files, every HTML page of the
project pages, and every titled page of another extension laid out with them,
starts with a banner: how many files are uncommitted and, once it is opened,
each file with how it changed (`added`, `modified` or `deleted`). It lists the
server's own changeset only, whichever client staged a file, and not what an
editor or a terminal session with another changeset left in other files. A file
that a client saved over such work is listed, and the controls commit or discard
that work with it ([Concurrent writers](#concurrent-writers)). A server started
without `--changeset` can share the changeset of the shell it was started from:
the banner then lists that shell's files too, and its controls commit or discard
them. With nothing uncommitted there is no banner. The pages the server renders
itself have none: the generic document page, a document's history, `/ops` and
the error pages.

For a request that may commit, the banner has two controls, which post to
[`/ops`](#operations-ops). Any other gets the count and the list alone.

- **Commit changes** posts `repo.commit` with the message typed beside it. A
  blank message is left out, so the commit gets the generated summary. The
  banner then names the new commit. The page does not reload, which could lose
  an edit being typed, so what it says of the documents is from before.
- **Discard changes** lists the files again and asks for confirmation. Only the
  confirming button posts `repo.discard` with `force: true`. **It drops
  everything the server has staged, whoever staged it**, also what was staged
  after the confirmation was shown. The page then reloads.

Files that could not be included are named: a commit leaves out one that is no
longer on disk, and a discard leaves one that another session has changed
since, in which case the page does not reload.

A refusal is shown in the banner with its problem's `detail`, and changes
nothing: `403` while a merge is in progress, `409` when another session has
overwritten a staged file. When the uncommitted files cannot be read, the
banner says that instead, without controls, and the server prints a `WARN:`
line with the reason.

The controls need JavaScript. Without it the banner still lists the files.

A server whose plan root is not a git repository, or an rdm built without the
`git` feature, has nothing to commit with, so its pages show no banner and no
control. Under `--autocommit` nothing stays staged, so the banner appears only
when a commit has failed.

### Committing on every mutation

Pass `rdm serve --autocommit`, or set `RDM_SERVER_AUTOCOMMIT=1` (`true` is
also accepted; any other value keeps the staging-only default, so an
unparseable value never silently opts in). Each mutation then lands a scoped
commit of its own. `--changeset <id>` (else `RDM_SESSION`) pins which
changeset the server attributes its writes to; a blank id falls back to the
ordinary session-resolution chain rather than naming a changeset `""`. The
changeset is resolved once, at startup, printed in the boot warning, and
advertised as `x-rdm-changeset`.

A commit that fails does not fail the request: the write is on disk, and is
answered as a success. The server prints an `ERROR` line on stderr that names
the `rdm commit --changeset <id>` to land it with. Do not send the request
again, which could apply the write twice.

### Concurrent writers

Because scoping is per changeset, a server and a CLI session working in the same
plan repo do not sweep up each other's uncommitted work in *different* files.
Two writers racing on the *same file* are a different matter, and are refused
rather than silently resolved — see the `409` rows below.

Writing the same file one after the other is not a race and is not refused. What
happens to the uncommitted work in it depends on who wrote last:

- **The server wrote last**, over what an editor or another session had left
  uncommitted. `repo.commit` commits that work too, and **`repo.discard` deletes
  it for good**: the file goes back to the last commit. Commit such work before
  saving the same document through the server.
- **The editor or the other session wrote last.** `repo.commit` is refused with
  a `409` (`ChangesetPathOverwritten`, below), and `repo.discard` leaves the file
  as it is and names it in `skipped`.

Requests are served concurrently, and writes, `repo.commit` and `repo.discard`
exclude each other while they touch the plan repo, across the server's requests
and every other rdm process:

- **A write is all or nothing.** A mutating request that fails — refused by a
  rule, out of date, or stopped by the disk — changes no document, and no
  request of the same server ever sees one of its documents. When the disk
  fails between two renames, another process can see one until it is undone.
- **A write that answered 2xx can be committed.** Its documents and its
  changeset's claim to them appear together, so a commit or a discard that
  overlaps it lands or undoes all of it or none.
- **A request is not a snapshot.** Each read returns a whole document, old or
  new; a request that reads several can see some from before another request's
  write and some from after. Only the documents a request *writes* are checked
  for having changed since it read them.
- **A request that waits too long for another process is refused** with a `409`
  (`PlanRepoBusy`). [When a write or a commit is refused](session-identity.md#when-a-write-or-a-commit-is-refused)
  says how long that is, and who takes no part in it.
- **`rdm remote pull`, `rdm resolve` and aborting a merge take part.** A pull
  asks its remote first, with nothing held up, and only then merges and
  applies what it got, as one step to everybody else. A write that waited for
  it and was based on a document it changed is refused as out of date
  (`StaleWrite`, `409`); any other lands on top of it.

## Content Negotiation

The server uses the `Accept` header to determine the response format:

- **`application/hal+json`** — JSON with `_links` for discoverability and `_embedded` for related resources. API consumers should prefer this format.
- **`text/html`** — HTML rendered from Askama templates. Browsers get a human-readable view automatically.
- **`application/json`** — Plain JSON without HAL links. The generic routes
  (`/ops`, `/projects/:project/docs…`) answer it with the operation's output
  as it is, and the project resources with the HAL resource without its
  `_links`.

An extension's route is negotiated over the media types it declares, the
first of them when the client names none it knows.

## Error Responses

Errors follow [RFC 9457 Problem Details](https://www.rfc-editor.org/rfc/rfc9457):

```json
{
  "type": "urn:rdm:error:project-not-found",
  "title": "Project not found",
  "status": 404,
  "detail": "No project with slug 'foo' exists in this plan repo."
}
```

An operation's error carries a class, and the status follows from it:
`invalid-input` is `400` (every input refusal, including those that were
`422` before the routes ran on operations), `not-found` `404`, `conflict`
and `refused` (a rule's or a subscriber's refusal) `409`, `upstream`
(something outside the server's machine, such as a git remote, failed or did not
answer) `502`, and `internal` `500`, whose detail is withheld. The `detail` is the operation's message,
which names input properties (`` `near_line` ``), not CLI flags. A request
without the [access level](#access-levels) for what it asks is `403`, and its
`detail` names the level. A request
a route cannot read at all — a malformed JSON body — is `422`, and a form
post of another content type `415`; both are Problem Details, as every error
is.
The few store errors a route maps itself follow an exhaustive mapping over
`rdm-core`'s error enum.

### Lost-update refusals (`409 Conflict`)

Two writers racing on the same document are refused rather than silently
resolved. Each refusal carries the core error's own message verbatim as `detail`,
and **nothing was written or committed**, so a `409` is always safe to retry
after re-reading. [When a write or a commit is refused](session-identity.md#when-a-write-or-a-commit-is-refused)
says what is compared, and what to do about each:

| Core error | When |
|------------|------|
| `StaleWrite` | The document changed after this request read it. |
| `ChangesetPathOverwritten` | Another session overwrote a path the changeset wrote. |
| `ChangesetDeletePathRecreated` | Another session created a path again that the changeset deleted. |
| `PlanRepoBusy` | Another rdm process held the plan repo for too long. |

### `reviewed` gate refusals (`409 Conflict`)

With `gates.reviewed` enabled, a `PATCH` that sets a phase's or task's
`status` to `reviewed` is refused with `409` until the review records exist
([`core-enforced-gates.md`](core-enforced-gates.md)), unless the request
overrides it (`override_gate`, see
[Routes run host operations](#routes-run-host-operations)). The `detail` is
the gates extension's message, which names the missing or broken record and
the command that fixes it. The server observes no checkout, so the worktree and HEAD
checks do not apply to it:

| Refusal | When |
|---------|------|
| `GateNoApprovedPlan` | No `approved` plan implements the item. |
| `GateNoApprovedChangeReview` | No approving `change/` review implements any of its approved plans. |
| `GateFollowUpChain` | The only approving reviews are follow-ups whose chain is broken: a review they follow did not approve, is not `addressed`, is missing, implements another plan, or does not end where the follow-up starts. The `detail` names that review. |
