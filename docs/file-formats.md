# File Formats

This document describes every file that `rdm` reads and writes in a plan repo. Use it to understand the structure, troubleshoot parsing issues, or hand-edit files when needed.

## Directory Layout

```
my-plans/
├── rdm.toml                          # repo-level configuration
└── projects/
    └── <project-slug>/
        ├── project.md                 # project metadata
        ├── roadmaps/
        │   └── <roadmap-slug>/
        │       ├── roadmap.md         # roadmap metadata and phase ordering
        │       ├── <slug>.md          # a phase; its number is its `phase:` field
        │       ├── phase-1-<slug>.md  # a phase as older rdm named it (still read)
        │       └── ...
        ├── tasks/
        │   ├── <task-slug>.md
        │   └── ...
        ├── plans/
        │   ├── <plan-slug>.md          # implementation plans
        │   └── ...
        ├── reviews/
        │   ├── <review-id>.md          # document and change reviews
        │   └── ...
        ├── runs/
        │   ├── <run-id>.md             # autonomous-lane run records
        │   └── ...
        └── archive/
            └── roadmaps/
                └── <roadmap-slug>/    # archived roadmaps (same structure)
```

Every markdown file follows the same pattern: YAML frontmatter between `---` delimiters, a blank line, then a free-form markdown body.

```
---
key: value
---

Markdown body starts here.
```

When editing frontmatter by hand, give every required text field a value: a
bare `null`, a `~` or nothing after the colon (`title:`) is an error, not an
empty or literal string — write `title: ""` or `title: "null"` if that is what
you mean. An optional field may be left empty or removed. A file whose
frontmatter cannot be read fails with its path and the line and column of the
problem.

### How rdm writes frontmatter

rdm reads frontmatter in any valid YAML style and writes it in one:

```
---
project: rdm
title: "fix: the parser"
status: wont-fix
priority: high
created: 2026-03-14
tags:
- parser
- "true"
- yes
close_reason: |
  Superseded by the roadmap.
  See `parser-rewrite`.

---
```

- **Layout.** Block style throughout: one key per line, a nested mapping
  indented two spaces, the items of a list at the column of their key. An
  empty list is `[]` and an empty mapping `{}`.
- **Strings.** A string is written bare where it cannot be read as anything
  else (`title: Fix the parser`). Otherwise it is in double quotes, with `"`
  and `\` inside it escaped by a backslash: `"fix: the parser"`, `""`,
  `"true"`, `"null"`, `"0755"`, `"1_000"`, `"say \"hi\": now"`. A tab in a
  single-line string is written `\t`, and U+2028 and U+2029 are written `\L`
  and `\P`. Single quotes are never written.
- **Dates and words like `yes`.** Dates (`2026-03-14`), timestamps
  (`2026-09-24T15:30:12.345Z`) and `yes`, `no`, `on` and `off` are written
  bare. To rdm each is text — `yes` is a tag named "yes", not a boolean —
  though other YAML tools may read them differently.
- **Multi-line strings.** A string with a line break in it is a literal block
  scalar: `|` when it ends in one line break, `|-` when it ends in none, `|+`
  when it ends in several. When its first line with text starts with a space
  or a tab, a digit gives the indentation (`|2-`), so that the space or tab is
  read as part of the value. Its lines are written as they are, a line that
  ends in spaces included, so an editor that strips trailing whitespace
  changes the value. A multi-line string holding a character a block scalar
  cannot carry (a carriage return, U+2028) is one double-quoted line with
  `\n` escapes instead.
- **Long lines.** A single-line string stays on the line of its key however
  long it is; it is never folded.
- **The empty line before the closing `---`.** When the last value of the
  frontmatter is a block scalar that ends in a line break — `close_reason`
  above — rdm leaves an empty line between it and the closing `---`. The
  empty line is what keeps that final line break: without it the value is
  read without one. Remove the line by hand and the value loses its last
  line break, nothing else.

A file written by an earlier version of rdm, or edited by hand in another
YAML style — single quotes, flow lists, folded scalars — keeps loading to the
same data. The next time rdm writes that file it is rewritten in the form
above, once: that write shows a frontmatter-only diff, and the write after it
shows none. rdm never rewrites files it has no other reason to write.

There is one exception, in a spelling rdm has never written: a YAML tag of
your own on an empty optional value (`completed: !foo`, `priority: !foo ~`).
rdm used to read the value as absent. It now refuses the file and names the
place, or, where the tag is one of the field's own values (`priority: !high`),
reads that value. Remove the tag to leave the field empty.

#### Keys rdm does not declare

A frontmatter key rdm does not read — another tool's annotation, a
field a later version of rdm adds — is kept through every rdm write, in any
document: roadmap, phase, task, plan, review, run or `project.md`.

```
---
project: rdm
title: Fix the parser
status: in-progress
priority: high
created: 2026-03-14
owner_tool: 1.10
external:
  ticket: 0123456
  labels: [parser, yes]
---
```

- **As written.** rdm does not read the value; it writes back the entry's
  text as it found it — spelling, quoting, flow or block style, tags and
  anchors. `1.10` stays `1.10` and `0123456` stays `0123456`. Its line breaks
  are written as line feeds, as everywhere else. In a frontmatter indented
  as a whole, each entry is moved to column 0 with every line of it shifted
  left by that indentation, so nested values and a block scalar's explicit
  indentation indicator (`|1`) read back the same.
- **After rdm's own keys.** rdm writes its own keys first, in the order
  above, then the top-level keys it does not declare in the order the file
  had them.
  The first write of a file that had them elsewhere moves them, once; the
  write after it shows no diff.
- **Inside rdm's own values.** A key rdm does not declare in one of the
  mappings it writes — a `gate_override`, a project's `source`, a review's
  `target` or `guidance`, a review comment and its `doc` and `anchor`, a run
  unit and its rounds — is kept too, as written, after the keys rdm writes in
  that mapping. It stays with the mapping it was in: a comment is told by its
  `id`, a unit by `unit` and `attempt`, a round by its position, the others by
  what they say (an override's reason, actor and date; a source's `repo`; an
  anchor's type and quoted text). When that mapping is gone or replaced — an
  override cleared, a comment removed or anchored elsewhere — its extra keys
  go with it.
- **Comments.** A comment between entries is dropped, as all comments are;
  one inside a value rdm does not declare is part of its text and is kept.
- **Aliases.** A value rdm does not declare that is an alias (`*base`) of an
  anchor on one of rdm's own keys cannot be kept, at the top level or inside
  one of rdm's values: rdm writes its keys without their anchors. rdm refuses to write such a file, and the error names the
  key and the alias. Inline the value, or move the anchor onto a key rdm does
  not declare.
- **`rdm promote`.** Promoting a task to a roadmap deletes the task file. Its
  keys rdm does not declare move onto the roadmap's first phase, except any a
  phase declares (`difficulty`, say), which are dropped rather than
  written twice. A key that moves but aliases an anchor on a dropped one
  makes the promote fail, as above, before it writes anything.

## `rdm.toml`

Repo-level configuration. Lives at the plan repo root. All fields are optional.

```toml
default_project = "fbm"       # used when --project is omitted
default_format = "human"       # human | json | table | markdown
stage = false                  # true = defer git commits until `rdm commit`
min_rdm_version = "0.25.0"     # older rdm binaries refuse this repo

[remote]
default = "origin"             # default git remote for push/pull

[gates]
reviewed = true                # enforce the `reviewed` transition gate

[projects.web.dispatch]
verify = "npm test"            # per-project override of dispatch.verify
```

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `default_project` | string | *(none)* | Project slug to use when `--project` is not passed |
| `default_format` | string | `"human"` | Output format. Valid values: `human`, `json`, `table`, `markdown` |
| `stage` | bool | `false` | When `true`, mutations write files but skip the git commit until you run `rdm commit` |
| `remote.default` | string | *(none)* | Default git remote name |
| `gates.reviewed` | bool | `false` | When `true`, `phase update --status reviewed` / `task update --status reviewed` refuse unless an approved plan, an approving `change/` review naming it, and a clean worktree all exist. Repo-only. See [`core-enforced-gates.md`](core-enforced-gates.md) |
| `guidance.documents` | string (glob) | `docs/guidance/*.md` | Where the project's guidance documents are, from the root of its source repository. Trimmed; blank counts as unset. A value that could match nothing (a leading `/` or `!`, or an empty, `.` or `..` segment other than one trailing `/`) is refused. Repo-only. See [`guidance.md`](guidance.md) |
| `citations.documents` | string (glob) | `docs/**/*.md` | Which documents the project's code comments can cite, from the root of its source repository. Trimmed, blank and refused as `guidance.documents` is. Repo-only. See [`citations.md`](citations.md) |
| `min_rdm_version` | string (semantic version) | *(none)* | The oldest rdm allowed to operate on this repo. A strict semantic version (`0.25.0`; not `0.25`, `v0.25.0` or padded with spaces); a malformed or non-string value is refused rather than ignored. A pre-release sorts below its release, so `0.25.0-dev` is refused by `0.25.0`; build metadata is ignored. Repo-only. See [Minimum rdm version](#minimum-rdm-version) |
| `extensions.required.<name>` | string (semantic version range) | *(none)* | An extension working on this repo needs, and the range of its version (`"^1.2"`). While one is not provided — neither compiled in nor trusted on this machine, or at a version outside the range — every command on the repo but `rdm ext` refuses. `required` is the only key allowed under `[extensions]`: a repo can never name the path or command that runs an extension. Repo-only. See [Required extensions](#required-extensions) |
| `projects.<name>` | table | *(none)* | Per-project overrides of the project-scopable keys (`dispatch.verify`, `gates.reviewed`, `default_branch`, `guidance.documents`, `citations.documents`), in the same shape as the top-level fields (e.g. `[projects.web.dispatch] verify = "..."`). Repo-only. Set with `rdm config set <key> <value> --project <name>` |

### Minimum rdm version

An rdm older than the declared `min_rdm_version` refuses every command on the repo, naming the required version, and so does `rdm serve`, which checks it once, when it starts. The check reads only this key, before the rest of `rdm.toml` is validated, so a newer repo's other settings cannot hide the refusal. Releases before this guard ignore the key. `rdm config set min_rdm_version <version>` refuses a version newer than the running rdm and writes nothing, so a typo cannot lock the repo against the binary that set it.

Set it to a *released* version: a development build reports the workspace version, so a minimum above it locks that build out.

rdm raises the key itself when it writes a roadmap, whose `phases` and `dependencies` it spells as `rdm:` links: the declared minimum becomes at least the first release that reads links (`0.24.2`), so a guarded older rdm refuses the repo instead of misreading it. A development build below that release stamps its own version instead, so it never locks itself out. The raise never lowers the value, leaves an equal or higher one untouched, and edits only that value (or adds the key as the first line), keeping the rest of `rdm.toml` byte for byte; it is staged with the roadmap in the same changeset. `rdm migrate links` raises it once, in its one changeset, when it respells at least one roadmap; respelling only plans and reviews leaves it alone, as those were always written as links. If `rdm.toml` is not valid TOML the raise cannot happen, so every command that writes a roadmap (`roadmap create`/`update`/`split`/`depend`/`undepend`, `phase create`/`remove`/`renumber`/`split`, `promote`, `migrate links` when it would respell a roadmap, ...) is refused with nothing written, and the error tells you to fix the file's TOML syntax; commands that write no roadmap keep warning about the malformed config and falling back as before. Releases before the guard ignore the key and misread link-spelled roadmaps, so upgrade every rdm that works on a shared plan repo.

Commands that never open a plan repo (`--version`, `--help`, bare `rdm cost`) are unaffected.

### Required extensions

```toml
[extensions.required]
acme = "^1.2"
```

Each entry names an extension (lowercase kebab-case) and a semantic version range. It is met when an extension of that name is registered at a version in the range: one compiled into this rdm, or an executable the user trusted on this machine with `rdm ext trust <name> --path <executable>` (recorded in the user's global config, never here). While any entry is unmet, every command on the repo — reads included — refuses, naming each unmet extension, its range, why it is unmet, and the `rdm ext trust` command for it; `rdm ext list|trust|untrust|doctor`, `--help`, `--version` and bare `rdm cost` still work. Any other key under `[extensions]`, or an entry that is not a range string, refuses every command but `rdm ext` too, rather than being ignored. See [`extension-host.md` § Required extensions](extension-host.md#required-extensions).

rdm never writes this table, so it never raises `min_rdm_version` for it. An rdm released before required extensions ignores the table and works on the repo as if nothing were required, so **set `min_rdm_version` to the first release that enforces it (the release after 0.25.0) alongside the table**: older binaries then refuse the repo instead of skipping the requirement.

`plan_review`, `hook_timeout_secs` and `max_refutations` are retired: a config that still sets one loads, the value has no effect, and `rdm config get` and `rdm config set` refuse the key. The line goes when rdm next rewrites the file.

A project-scopable key resolves for a project in this order: its environment override (for `gates.reviewed`, `RDM_REVIEWED_GATE` first, the variable the gate itself honors; then `RDM_<KEY>`, e.g. `RDM_DISPATCH_VERIFY`; a boolean key's override must be the literal `true` or `false`, or resolution fails naming the variable), then `[projects.<name>]`, then the plan-repo-wide value, then the global config (only for `default_branch`, which is not repo-only), then the default. A blank `dispatch.verify`, `guidance.documents` or `citations.documents` counts as unset at every layer. `rdm config get <key> --project <name>` and `rdm config list --project <name>` report the resolved value and its source; `--project` on `config` is always explicit and is never taken from `RDM_PROJECT` or `default_project`.

`default_branch` is resolved this way for the command's project by every consumer, with `RDM_DEFAULT_BRANCH` overriding it: the `phase update`/`task update` needs-review "nothing to review" warning, `--source` and `rdm review source` binding, the `change/` review merge-base (beneath the project frontmatter's `source.default_branch`, which still wins where it is set), and `rdm info`.

`guidance.documents` is resolved this way for the command's project by `rdm guidance list` and `rdm guidance show`, with `RDM_GUIDANCE_DOCUMENTS` overriding it. The guidance documents themselves live in the source repository, not the plan repo; [`guidance.md`](guidance.md) describes their format.

`citations.documents` is resolved this way for the command's project by `rdm citation to`, `from` and `list` and by `rdm tour`, with `RDM_CITATIONS_DOCUMENTS` overriding it. The documents live in the source repository, as the code citing them does; see [`citations.md`](citations.md).

A global config file at `~/.config/rdm/config.toml` supports the same fields plus `root` (path to the plan repo). Repo-level settings in `rdm.toml` override global settings. The `--project` flag, `RDM_PROJECT` env var, and `default_project` config form a resolution chain (flag wins).

The global config alone also holds the executable extensions you trust, one table each:

```toml
[extensions.trusted.acme]
path = "/opt/acme/bin/rdm-ext-acme"   # absolute; the executable at this path runs as you
```

| Field | Type | Description |
|-------|------|-------------|
| `extensions.trusted.<name>.path` | string (absolute path) | The executable trusted as extension `<name>` (lowercase kebab-case). Recorded as given, symlinks unresolved, so replacing the file at the path needs no re-trust. A relative path, a name that is not kebab-case or any other key makes the file malformed: rdm warns and ignores it, trusting nothing. Written by `rdm ext trust <name> --path <executable>` and removed by `rdm ext untrust <name>`. Global-only. See [Trust](extension-host.md#trust) |

And the agent and the place that `rdm agent launch` uses when it is given no flag, with the commands that open and show a session in your editor:

```toml
[agents]
default_agent = "claude"
default_place = "background"
editor_command = ["emacsclient", "--eval", "--", "(my-agent-open)"]
editor_focus_command = ["emacsclient", "--eval", "--", "(my-agent-focus)"]
```

| Field | Type | Description |
|-------|------|-------------|
| `agents.default_agent` | string (`claude`, `codex` or `pi`) | The agent for a launch without `--agent`. `claude` when absent |
| `agents.default_place` | string (`tmux`, `background` or `editor`) | The place for a launch without `--place`. When absent, `tmux` inside tmux and `background` elsewhere. `codex` and `pi` do not run in `background` |
| `agents.editor_command` | list of strings | The program, and its first arguments, that opens a session in the place `editor`. rdm adds the directory, the agent, the name, the prompt and the session id. Needed for that place only. Global-only: in a plan repo's `rdm.toml` it makes launches in the editor refuse. See [Sessions in an editor](agent-sessions.md#sessions-in-an-editor) |
| `agents.editor_focus_command` | list of strings | The program, and its first arguments, that shows such a session. rdm adds the session id. Optional; global-only like `editor_command` |

Edit this table by hand. A default that is none of these values makes `rdm agent launch` refuse, unless both flags are given; an unusable editor command makes it refuse in the place `editor`; an unknown key is ignored with a warning. Other commands do not read the table, and one that rewrites the file keeps it. See [Agent sessions](agent-sessions.md#your-defaults).

The settings that say what each request to `rdm serve` may do are global-only too:

```toml
[server]
allow_sync = true
sync_timeout = 90

[server.access]
user_header = "Tailscale-User-Login"
capability_header = "Tailscale-App-Capabilities"
capability = "example.com/cap/rdm"
```

| Field | Type | Description |
|-------|------|-------------|
| `server.allow_sync` | boolean | Whether requests may fetch, pull and push the plan repo's remotes. `false` when absent. See [Syncing with a remote](rest-api.md#syncing-with-a-remote) |
| `server.sync_timeout` | integer (seconds, 1 to 3600) | How long each of those may wait for the remote. `45` when absent |
| `server.access.user_header` | string (header name) | The header a proxy on this machine names the user in |
| `server.access.capability_header` | string (header name) | The header with what the user was granted |
| `server.access.capability` | string | The capability in it that holds the user's level |
| `server.access.level` | string (`read`, `write`, `commit` or `sync`) | One level for every named user, instead of a capability |
| `server.access.cloudflare` | boolean | Whether the user is the one [Cloudflare Access's token](rest-api.md#behind-cloudflare-access) names, instead of a header's. Needs `level`. `false` when absent |
| `server.access.hook` | string (URL) | The [authorization hook](rest-api.md#authorization-hook) that is asked about each request, instead of all the above. `http://` on `localhost` or a loopback address. Its path and query may hold a secret: `rdm config` shows neither |
| `server.access.hook_headers` | string (header names, comma-separated) | The headers of a request that the hook is sent. Needed with `hook` |
| `server.access.hook_timeout` | integer (seconds, 1 to 60) | How long the hook has for each answer. `5` when absent |

Set them with `rdm config set <key> <value> --global`. A flag of `rdm serve`, or its `RDM_SERVER_*` variable, overrides each. In `rdm.toml` they have no effect, and `rdm serve` warns about them. See [Access levels](rest-api.md#access-levels) for which of the access settings go together.

Any other key under `[server]` makes the file malformed, so a misspelled setting is not silently ignored: other commands warn and ignore the file, and `rdm serve` does not start. A command that rewrites the file (`rdm config set --global`, `rdm ext trust` and `untrust`, `rdm init`) leaves one it cannot read as it is.

## `project.md`

Located at `projects/<slug>/project.md`. Created by `rdm project create`.

```yaml
---
name: fbm
title: Fantasy Baseball Manager
source:
  repo: https://github.com/acme/fbm
  default_branch: main
---

Optional project-level notes in the markdown body.
```

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `name` | yes | string | Project slug (matches the directory name) |
| `title` | yes | string | Human-readable project title |
| `source` | no | object | The code repository this project's `rdm:src/` links resolve against — `{ repo: String, default_branch: Option<String> }` |

## `roadmap.md`

Located at `projects/<project>/roadmaps/<roadmap-slug>/roadmap.md`. Created by `rdm roadmap create`.

```yaml
---
project: fbm
roadmap: two-way-players
title: Two-Way Player Identity
phases:
  - rdm:phase/two-way-players/phase-1-core-valuation
  - rdm:phase/two-way-players/phase-2-keeper-service
  - rdm:phase/two-way-players/phase-3-draft-engine
dependencies:
  - rdm:roadmap/keeper-surplus-value
---

This roadmap establishes a unified identity model for two-way players
so that pitching and hitting value are combined into a single ranking.
```

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `project` | yes | string | Project slug this roadmap belongs to |
| `roadmap` | yes | string | Roadmap slug (matches the directory name) |
| `title` | yes | string | Human-readable title |
| `phases` | yes | list of strings | Ordered list of this roadmap's phases, each an `rdm:phase/<roadmap>/<stem>` link (the stem is the file name without `.md`) |
| `dependencies` | no | list of strings | Roadmaps that must complete before this one, each an `rdm:roadmap/<slug>` link |

When you create a phase with `rdm phase create`, its link is appended to `phases` automatically. Phases are listed and ordered by their phase number, not by the `phases` list.

`rdm phase create --number <n>` on a number a phase already holds inserts the new phase there: every phase numbered `n` or higher moves up one, the phases below are not rewritten. That, `rdm phase renumber` and `rdm phase split` rewrite `phases` to mirror the phase files in their new number order, and drops any entry that names no phase file (it named nothing, and `roadmap show` already ignores it). It rewrites the roadmap file only when the list changes.

rdm writes both lists as links. It still reads bare stems and slugs (`- phase-1-core-valuation`, `- keeper-surplus-value`), as rdm wrote them before, and a list mixing both spellings, keeping its order; a roadmap in either spelling lists, shows and resolves the same. Reading never rewrites a file: a bare entry is rewritten as a link the next time rdm writes that roadmap. `rdm migrate links` respells a whole repo at once, every project, active and archived roadmaps alike: it rewrites only the reference entries themselves, keeping key order, quoting, comments, unknown keys, line endings and the body byte for byte, and stages every change in one changeset. A respelled entry keeps its quote style unless its value holds a line break or another character YAML cannot write raw (a control character, DEL, NEL, U+2028/U+2029, a byte-order mark): such an entry is written double-quoted with YAML escapes (`\n`, `\t`, `\xNN`, `\uNNNN`), so it reads back unchanged. A tagged entry (`- !!str phase-2-b`) keeps its tag, and a one-line block-scalar entry (`- |-` over `phase-3-c`) keeps its indicator and indentation. Entries no link can spell (a stem containing `/`), entries already written as links, and a `dependencies` left null (`dependencies: null`, `~` or empty) are left as written, so running it again stages nothing. A bare entry whose value YAML shares with another place in the file is left as written as well, because respelling it in place would change every other value read through the anchor, keys rdm does not know included: an entry that defines an anchor (`- &a phase-1-a`), every item of a list that defines one (`phases: &ps`), and an alias, as an item (`- *a`) or as the whole field (`dependencies: *ps`). A block-scalar entry written over more than one line is left too. The command never leaves these silently: every run, dry or not, lists each one (path, field, value and reason — `anchored`, `aliased` or `multi-line block scalar`, to edit by hand), and with nothing else to respell it prints `No bare references to migrate; N left as written:` followed by that list. Only the reference fields named above are respelled: a review's `target` (a mapping, with no string spelling yet), a review comment's `document` (nested in the `comments` list) and a run record's `roadmap`/`task`/`units[].unit` (whose reader does not read links yet) are left as they are. `rdm migrate links --dry-run` lists the documents and fields it would change, and the entries it would leave (`--format json` too: `documents[]`, `min_rdm_version`, and `skipped[]` with `path`, `project`, `kind`, `id`, `field`, `value` and `reason` — `anchored`, `alias` or `multi-line-block`), and stages nothing. An `rdm:` entry that is not a link to one of this roadmap's phases (in `phases`) or to a roadmap (in `dependencies`) is kept verbatim and treated like an unknown stem or slug.

## Phase Files

Located at `projects/<project>/roadmaps/<roadmap>/<stem>.md`. Created by `rdm phase create`.

A phase's identity is its file's stem; its number lives only in its `phase:` field. `rdm phase create core-valuation` (and `rdm promote`, `rdm promote --into` and rdm-server's `POST …/phases`) writes `core-valuation.md` with `phase:` set to the assigned number. Older rdm wrote `phase-<n>-<slug>.md`, putting the number in the name too: such files keep their names forever — there is no migration — and a roadmap holding both kinds of file is fully supported. Any `.md` file in the roadmap directory other than `roadmap.md` is a phase.

A phase identifier — in a command (`rdm phase show <id>`), a link (`rdm:phase/<roadmap>/<id>`) or a review target (`phase/<roadmap>/<id>`) — resolves in this order:

1. a number names the phase whose `phase:` field is that number;
2. otherwise an exact stem names the phase stored under it;
3. otherwise a legacy `phase-<n>-<slug>` identifier names the bare `<slug>.md` phase, whatever `<n>` is (the stripped number is ignored, since a legacy stem's number need not be the phase's current one), silently;
4. otherwise the identifier passes through as a stem, which names no phase.

The legacy alias runs one way: `core-valuation` never names a `phase-1-core-valuation.md` file. `roadmap` (and `phase-<n>-roadmap`) never names a phase, because `roadmap.md` is the roadmap's own document. A new phase's slug is therefore refused when it is `roadmap`, when it is not a single path segment (it holds a `/` or a `\`, so its file would not be `<slug>.md` directly in the roadmap's directory), when it starts `phase-<n>-` (drop the prefix — the number is the `phase:` field), or when an existing `phase-<n>-<slug>` phase of the roadmap already claims it.

`rdm phase renumber`, `rdm phase split` and an inserting `rdm phase create --number` reorganize a roadmap without renaming any file; [`docs/phase-identity.md`](phase-identity.md) records the identity rules behind them — why only stem-spelled references are stable, why the alias runs one way, and why there is no migration.

`rdm roadmap split` keeps every phase's file name: the phases that stay are renumbered in place, so references to them keep resolving, and the extracted phases move to the new roadmap under their own names, where a reference must name the new roadmap.

For the sections of a phase body and the rules for an acceptance criterion, see "Authoring rules" in the [`rdm-roadmap` skill](../plugins/rdm/skills/roadmap/SKILL.md#authoring-rules).

```yaml
---
phase: 1
title: Core valuation layer
status: done
completed: 2026-03-13
commit: a1b2c3d
---

## Context

The current valuation engine treats pitchers and hitters as separate entities...

## Approach

Add a `PlayerType::TwoWay` variant and merge pitching and hitting projections in the
valuation service. This consolidates dual-position players into a single row while
preserving the accuracy of their combined positional value.

## Acceptance Criteria

- [ ] Two-way players appear as a single row in rankings
- [ ] Combined WAR accounts for both pitching and hitting value
```

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `phase` | yes | integer | 1-based phase number |
| `title` | yes | string | Human-readable title |
| `status` | yes | string | `not-started` \| `in-progress` \| `needs-review` \| `reviewed` \| `done` \| `blocked` \| `wont-fix` |
| `completed` | no | date | Completion date (YYYY-MM-DD). Set automatically when status becomes `done` or `wont-fix` |
| `commit` | no | string | Git commit SHA. Recorded by the `--commit` flag on `phase update` (as `rdm-land` does after a land) |
| `gate_override` | no | object | An operator's recorded bypass of the `reviewed` transition gate. See below |

### The `gate_override` block

Both phase and task files may carry a `gate_override` block, written by
`--override-gate "<reason>"` when an operator bypasses the core `reviewed`
transition gate's record preconditions:

```yaml
gate_override:
  reason: "operator: hotfix, plan filed retroactively"
  actor: alice
  at: 2026-09-13
```

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `reason` | yes | string | Why the gate was bypassed, verbatim as the operator typed it. Never empty |
| `actor` | yes | string | Who bypassed it, resolved like a review's author (`RDM_REVIEW_AUTHOR`, then `$USER`) |
| `at` | yes | date | The date the bypass was recorded (YYYY-MM-DD) |

The block is **absent entirely** unless an override is in force — a file that
was never overridden serializes exactly as it did before the gate existed — and
is **removed** whenever the item leaves `reviewed`, so a stale override can
never authorize a later `reviewed` write. See
[`core-enforced-gates.md`](core-enforced-gates.md).

### Status transitions

`not-started` &rarr; `in-progress` &rarr; `needs-review` &rarr; `reviewed` &rarr; `done`

A phase can also be `blocked` from any non-terminal state. A phase can also be marked `wont-fix` from any non-terminal state. Both `done` and `wont-fix` are terminal.

## Task Files

Located at `projects/<project>/tasks/<slug>.md`. Created by `rdm task create`.

```yaml
---
project: fbm
title: Fix barrel column NULL for 2024 statcast data
status: open
priority: high
created: 2026-03-14
tags:
  - data
  - statcast
---

The `barrel` column in the 2024 statcast import returns NULL for all rows.
This appears to be a schema change in the upstream CSV — the column was
renamed to `barrel_pct`.
```

| Field | Required | Type | Default | Description |
|-------|----------|------|---------|-------------|
| `project` | yes | string | | Project slug |
| `title` | yes | string | | Human-readable title |
| `status` | yes | string | `open` | `open` \| `in-progress` \| `needs-review` \| `reviewed` \| `done` \| `wont-fix` |
| `priority` | yes | string | `medium` | `low` \| `medium` \| `high` \| `critical` |
| `created` | yes | date | *(today)* | Creation date (YYYY-MM-DD). Set automatically |
| `tags` | no | list of strings | | Free-form labels for filtering |
| `completed` | no | date | | Completion date (YYYY-MM-DD). Set automatically when status becomes `done` or `wont-fix` |
| `commit` | no | string | | Git commit SHA |
| `gate_override` | no | object | | An operator's recorded bypass of the `reviewed` transition gate — same shape and lifecycle as a phase's, documented above |

### Status transitions

`open` &rarr; `in-progress` &rarr; `needs-review` &rarr; `reviewed` &rarr; `done`

A task can also be marked `wont-fix` from any non-terminal state. Both `done` and `wont-fix` are terminal.

### Priority ordering

`low` &lt; `medium` &lt; `high` &lt; `critical`

## Plan Files

Located at `projects/<project>/plans/<slug>.md`. Created by `rdm plan create`.

An implementation plan describes *how* one phase or task will be implemented. It is a
document in its own right — separate from the phase body — so that it can be reviewed
with anchored comments, revised without drifting the anchors of reviews on the phase,
and superseded by a later attempt while the earlier one stays readable.

```yaml
---
project: rdm
plan: impl-auth-v2
title: Auth implementation, second attempt
implements: rdm:phase/auth/phase-1-design
supersedes: rdm:plan/impl-auth-v1
status: changes-requested
created: 2026-03-14
updated: 2026-03-15
---

## Approach

Extract the token verifier behind a trait, then swap the backing store.
```

| Field | Required | Type | Default | Description |
|-------|----------|------|---------|-------------|
| `project` | yes | string | | Project slug |
| `plan` | yes | string | | Plan slug (matches the file stem) |
| `title` | yes | string | | Human-readable title |
| `implements` | yes | item ref | | Exactly one `rdm:phase/<roadmap>/<stem>` or `rdm:task/<slug>` — the item this plan implements |
| `supersedes` | no | item ref | | An `rdm:plan/<slug>` naming the earlier plan this one replaces |
| `status` | yes | string | `draft` | `draft` \| `approved` \| `changes-requested` \| `superseded` |
| `created` | yes | date | *(today)* | Creation date (YYYY-MM-DD). Set automatically |
| `updated` | yes | date | *(today)* | Last-modified date (YYYY-MM-DD). Set automatically |

`implements` and `supersedes` use the same `rdm:` item-reference grammar as `rdm review --on`
and `rdm:` body links. A bare `phase/auth/phase-1-design`
(no `rdm:` prefix) is accepted when parsing a hand-edited file; rdm always writes the
`rdm:` form back. `rdm migrate links` respells such a hand-edited value in place, as it does a
review's bare `implements`, and leaves a null one (`supersedes: ~`) as written. Neither reference is validated at parse time — a plan whose
implemented phase or task was renamed or deleted still loads, so renames never corrupt
the plan store. Existence is checked when a plan is *created*.

Note that `implements` is frontmatter, not a body link, so `rdm link check` does not
validate it — only `rdm:` links inside a plan's markdown body are checked.

### Status transitions

A plan's status is **derived from reviews**, never set with a status flag:

- `draft` &rarr; `approved` — a review on `plan/<slug>` was submitted with verdict `approve`
- `draft` &rarr; `changes-requested` — ...submitted with verdict `request-changes`
- a verdict of `comment` leaves the status unchanged
- any state &rarr; `superseded` — a later plan named this one in its `supersedes` field

`superseded` is terminal: a review submitted against an already-superseded plan never
downgrades it back to `approved` or `changes-requested`.

## Review Files

Located at `projects/<project>/reviews/<id>.md`. Created by `rdm review start`.

Everything but the overall summary lives in the frontmatter, including the full
comment list; the body below it is the summary.

### Review targets

A review's `target` is a tagged mapping keyed on `kind`:

| `kind` | Fields | Reference syntax |
|--------|--------|------------------|
| `roadmap` | `roadmap` | `roadmap/<slug>` |
| `phase` | `roadmap`, `stem` | `phase/<roadmap-slug>/<stem-or-number>` |
| `task` | `slug` | `task/<slug>` |
| `plan` | `slug` | `plan/<slug>` |
| `change` | `head`, `base` | `change/<sha-or-rev>` |

A `change` target reviews **code in the project's source repository**, not a
plan-repo document:

```yaml
---
id: 2026-07-01-1430-a1b2
author: ed
target:
  kind: change
  head: 1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e   # always a full 40-char SHA
  base: 9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a   # the merge-base, or --base
change_branch: roadmap/auth
implements: rdm:plan/impl-auth-v2
state: submitted
verdict: request-changes
created: 2026-07-01T14:30:00Z
comments:
  - id: 1
    status: open
    anchor:
      anchor_type: file-quote
      path: rdm-kernel/src/link.rs
      quote: "fn parse(uri: &str)"
      occurrence: 1
      start_line: 142
      end_line: 142
    body: The error path loses the original URI.
---
```

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `head` | yes | string | Full 40-character SHA of the reviewed tip. Whatever revision the operator names (`HEAD`, a branch, an abbreviated sha) is rev-parsed before it is stored |
| `base` | no | string | The revision the change is diffed against — `--base`, else the merge-base with the project's default branch. **Provenance, not identity**: the reference grammar is `change/<head>` only |
| `change_branch` | no | string | Source-repo branch the change was on, used to pick the tip anchor drift is measured against. Absent on a detached HEAD |
| `implements` | no | item ref | The `rdm:plan/<slug>` this change implements. Only meaningful on a `change` target; absent on every other kind, so every pre-existing review file still loads |
| `follows` | no | string | Id of the earlier `change` review this one follows. Present only on a follow-up, written once by `rdm review start --follows <id>` |
| `rechecked` | no | list of strings | The [`gating`](#comment-fields) comments of earlier reviews that this follow-up checked again, each as `rdm:review/<id>#c<n>`. Written once by `rdm review start --follows <id> --rechecked <links>`; absent when there is none |
| `guidance` | no | object | The project [guidance](guidance.md) the review was judged by. On a review of any target kind, not only a change |

`guidance` holds the source-repository commit the documents were read at and
their paths, written once by `rdm review start --guidance <json>`. An empty
`documents` says that no document applied; no `guidance` key says that none was
recorded:

```yaml
guidance:
  revision: 9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a9b2d1c0a   # always a full 40-char SHA
  documents:
    - docs/guidance/testing.md
```

A **follow-up** review covers only the commits after the review it follows, so
its `base` is that review's `head`:

```yaml
---
id: 2026-07-01-1512-c3d4
author: ed
target:
  kind: change
  head: 5e7a3b9c5e7a3b9c5e7a3b9c5e7a3b9c5e7a3b9c
  base: 1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e1f0c9a4e   # the followed review's head
change_branch: roadmap/auth
implements: rdm:plan/impl-auth-v2                  # inherited from the followed review
follows: 2026-07-01-1430-a1b2
state: submitted
verdict: approve
created: 2026-07-01T15:12:00Z
comments: []
---
```

See [`change-reviews.md`](change-reviews.md#follow-up-reviews---follows) for
the rules, and [`core-enforced-gates.md`](core-enforced-gates.md#follow-up-chains)
for how the `reviewed` gate reads a chain of them.

`head`, `base` and a comment's `applied_commit` stay raw SHAs on disk; rdm
derives `rdm:src@<sha>` commit links from the source-repository ones on read
(see
[`change-reviews.md`](change-reviews.md#commit-references-are-links)).

`rdm:change/<sha>` is **not** a valid link — `change` names a review target, not
a linkable document. Link the commit with `rdm:src@<sha>`, or code at it with
`rdm:src/<path>@<sha>`, instead. See [`link-grammar.md`](link-grammar.md) for
every `rdm:` form.

### Anchors

A comment's `anchor` is a tagged mapping keyed on `anchor_type`. An
unrecognized type keeps every field and value when the review is rewritten
(key order is not preserved), so an older binary never corrupts a review it
does not fully understand.

| `anchor_type` | Fields | Used by |
|---------------|--------|---------|
| `text-quote` | `quote`, `prefix`, `suffix` | Every plan-repo document target |
| `line-range` | `start_line`, `end_line`, `snippet` | Every plan-repo document target |
| `file-quote` | `path`, `quote`, `occurrence`, `start_line`, `end_line` | A `change` target |

A `line-range` anchor (`rdm review comment --line <start>[-<end>]`, or the REST
add-comment `line` field) names **1-based lines of the document body as it was
at the review's `created_commit`** — frontmatter excluded, exactly the body
`show --at <created_commit>` returns and the numbering `show --numbered`
prints (lines split like Rust's `str::lines`: a trailing newline opens no extra
line, and a `\r\n` terminator is not part of a line). For a roadmap review's
`--doc phase/<stem>` comment the lines are that phase's body. `snippet` is the
text of those lines (interior newlines kept, the last terminator dropped),
captured by rdm when the comment is written — a caller never supplies it, and a
hand-built `line-range` anchor is refused on write. The range is **never
remapped** through later edits: it resolves only where the same-numbered lines
still equal `snippet`, so any edit to or above the range reads as drifted, and
the stored snippet is always shown. A `line-range` mapping with missing or
malformed fields (`start_line` of 0, `end_line` before `start_line`, a
different field shape) loads as an unrecognized anchor and keeps every field
and value (key order is not preserved).

`file-quote` deliberately stores **no** surrounding context: the review file
lives in the plan repo, and nothing from the source repository beyond the quote
the reviewer chose is ever embedded in it. Duplicate occurrences are
disambiguated with `occurrence` (1-based) plus the recorded line range, which
is also what lets `rdm review show` emit a head-pinned
`rdm:src/<path>@<head>#L<start>-L<end>` permalink with no source checkout
present.

The full model — hunk-restricted anchoring, resolved/drifted/unresolved
detection, the `implements` inference rules, and the never-write-the-source-repo
invariant — is recorded in [`change-reviews.md`](change-reviews.md).

### Comment fields

Each entry in `comments` is a mapping:

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `id` | yes | integer | Ordinal identifier, unique within the review |
| `doc` | no | mapping | Roadmap reviews only: `{kind: phase, stem: …}` points the comment at one of the roadmap's phases |
| `status` | yes | enum | `open`, `addressed`, or `wont-fix` |
| `applied_commit` | no | string | Commit SHA recorded when the comment was addressed |
| `applied_commit_repo` | no | enum | `source` or `plan`: the repository `applied_commit` was resolved in. Absent on a comment with no `applied_commit` and on a record written before this field existed, which reads as the repository the review's target kind implies (`source` for `change`, `plan` for every other kind) |
| `anchor` | no | mapping | Where the comment points (see [Anchors](#anchors)) |
| `anchor_state` | no | enum | Why an anchorless comment has no anchor (below). Never present on an anchored comment |
| `intended_path` | no | string | The repo-relative source file an anchorless `change` review comment was about. Never present on an anchored comment or on another review kind |
| `document` | no | string | The plan-repo document an anchorless `change` review comment is about, as an `rdm:<kind>/<id>` reference (`rdm:phase/<roadmap>/<stem>`, `rdm:task/<slug>`, `rdm:plan/<slug>`, `rdm:roadmap/<slug>`). Such a comment's `anchor_state` is `whole-document`. Never present on an anchored comment or on another review kind; an absent key means none, and every review written before the field existed loads unchanged |
| `gating` | no | boolean | `true` on a comment of a `change` review that holds the change back until a later review checks it again (`rdm review comment --gating`). Never changed after the comment is written; an absent key means `false` |
| `body` | yes | string | The comment text (Markdown) |
| `reply` | no | string | Agent note set when the comment is addressed or needs clarification |

`anchor_state` takes one of these values:

| Value | Meaning |
|-------|---------|
| `whole-document` | Written without a quote **on purpose** — about the whole document (or, with `intended_path`, the whole file). Stamped automatically on any comment added without an anchor or a reason |
| `quote-not-found` | The quote was not in the document or file |
| `ambiguous` | The quote occurs more than once and no occurrence was chosen |
| `occurrence-out-of-range` | The chosen occurrence exceeds the match count |
| `outside-hunk` | The quote lies outside every hunk the change touches, or the writer had no hunk to anchor into |
| `path-missing` | The path does not exist at the reviewed head, is not repo-relative, or the writer had no usable path |
| `path-not-a-file` | The path names a directory or submodule |
| `path-not-linkable` | The path contains `@` or `#`, which the `rdm:src/` permalink grammar reserves |
| `head-not-in-source` | The source repository does not contain the reviewed head |
| `start-fallback` | The writer fell back to the start of the finding's span |
| `line-out-of-range` | The `--line` range runs past the end of the document at the review's `created_commit` |

**Compatibility rule.** Both fields are optional and every review written
before they existed loads unchanged. An **absent** `anchor_state` on an
anchorless comment means **not recorded** — it is never read as
`whole-document` — and review JSON reports it as the reserved string
`"not-recorded"`. An anchored comment never carries either field: its anchor is
authoritative. A value this build does not recognize (written by a newer rdm)
round-trips verbatim, as an unrecognized `anchor_type` is kept. Neither field
is a link: the read-time link every comment carries is review JSON's `target`
object, derived on read (see `docs/change-reviews.md` § "Every comment carries a
link").

## Run Files

Located at `projects/<project>/runs/<id>.md`. Created by `rdm run record`, and
updated by `rdm run unit-start`, `rdm run round`, `rdm run unit-end` and
`rdm run close`. A run records **what ran, where, when**: which lane driver
drove which roadmap or task, in which Claude Code session, and — per dispatched
unit — over which time window with what outcome, and optionally the profile
each of the unit's rounds ran on. Everything lives in the frontmatter; the body
is always empty.

```yaml
---
id: 2026-09-24-1530-a1b2
project: rdm
driver: autopilot
roadmap: autopilot-run-accounting
session_uuid: 0f3c9a1e-1111-4222-8333-444455556666
args: autopilot-run-accounting --max 3
status: closed
started: 2026-09-24T15:30:12.345Z
ended: 2026-09-24T16:40:00.001Z
stop_reason: all phases reviewed
units:
- unit: phase-3-run-artifact
  attempt: 1
  started: 2026-09-24T15:31:00Z
  ended: 2026-09-24T15:58:10Z
  outcome: rework
- unit: phase-3-run-artifact
  attempt: 2
  started: 2026-09-24T15:59:02Z
  ended: 2026-09-24T16:20:44Z
  outcome: reviewed
  rounds:
  - step: implement
    model: opus
    effort: medium
    round: 0
  - step: implement-rework
    model: fable
    effort: high
    round: 1
    provider: anthropic
---
```

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `id` | yes | string | `YYYY-MM-DD-HHMM-xxxx`, minted from the record time with a collision-probed suffix (the review-id contract); also the file stem |
| `project` | yes | string | Project the run belongs to |
| `driver` | yes | string | `autopilot` or `dispatch-phase` |
| `roadmap` / `task` | exactly one | string | Slug of the roadmap or task the run drives |
| `session_uuid` | no | string | Raw Claude Code session uuid (see below). Absent when none was captured |
| `args` | no | string | Free-form invocation arguments of the driver |
| `status` | yes | string | `open`, `closed` or `abandoned` |
| `started` | yes | datetime | When the run was recorded (RFC 3339, sub-second precision kept) |
| `ended` | no | datetime | When the run was closed or abandoned |
| `stop_reason` | no | string | Why the run stopped, set by `rdm run close --stop-reason` |
| `units` | yes | list | Unit entries in start order: `unit` (phase stem, or the task slug on a task run), `attempt`, `started`, and once ended `ended` and a free-form non-empty `outcome`; optionally `rounds`, the unit's [round entries](#round-entries) in the order recorded |

### Status and completeness

`status` starts `open` and moves once, via `rdm run close`, to `closed`
(the default) or `abandoned` (`--status abandoned`, for an interrupted run).
Both are terminal: a closed or abandoned run refuses further unit and close
writes.

- A run still `open` is **incomplete** — in flight, or left behind by a
  session that died before closing it. It still loads, and `rdm run show` /
  `rdm run list` label it incomplete.
- A unit entry with no `ended` is **incomplete**. At most one unit is open at a
  time: `unit-start` is refused while another unit is open, and `unit-end`
  always ends that one. Closing a run with a unit still open is allowed; that
  unit simply stays incomplete.

### Attempt ordinals

On a roadmap run, `--unit` accepts a phase stem or number and is stored as the
resolved stem; on a task run it must be the run's task slug. A unit's `attempt`
is one more than the number of entries this run already has for that unit, so a
rework re-dispatch appends a second entry (`attempt: 2`) rather than changing
the first.

### Round entries

A unit's `rounds` list records the profile each of its rounds ran on. Each entry:

| Field | Required | Type | Description |
|-------|----------|------|-------------|
| `step` | yes | string | The dispatch step the round resolved, as `rdm model resolve` accepts it (e.g. `implement`, `implement-rework`) |
| `model` | yes | string | The model id rdm **requested** for the round, as core resolved it — never the transcript's `message.model`, which is whatever the gateway answered with |
| `effort` | yes | string | The reasoning effort the round requested: `low`, `medium`, `high`, `xhigh` or `max` |
| `round` | yes | integer | `0` for the unit's initial resolution of a step; higher for its revise/rework rounds |
| `provider` | no | string | The provider the round was routed to; absent until the lane records one |

Record an entry on the run's open unit with:

```bash
rdm run round <id> --step <step> --model <id> --effort <effort> --round <n> [--provider <label>] [--project <p>]
```

It is refused, leaving the file unchanged, when the run is closed or abandoned,
when the run has no open unit (start one with `rdm run unit-start`), when
`--model` is empty, or when `--step` or `--effort` is not one rdm knows. An
empty `--provider` is treated as absent. rdm attaches no meaning to an entry: it
does not check that round numbers increase or compare one round with another, so
comparing rounds is the reader's job. A unit with no entries omits the `rounds`
key, so a run recorded before round entries existed loads unchanged. `rdm run
show` lists each unit's entries beneath it; in `--format json` every unit
carries a `rounds` array, empty when it has none.

### Session capture

`rdm run record` stores `--session-uuid` when given, else the raw value of
`CLAUDE_CODE_SESSION_ID` when it is set and non-empty, else nothing. It never
stores the hashed changeset session id and consults no other harness variable,
because only the raw Claude Code uuid names a transcript directory. A run with
no `session_uuid` cannot be joined to spend, and `rdm run record` says so on
stderr. Every timestamp is the CLI's own clock at the moment of the call.

### Dangling targets

The `roadmap` / `task` target is checked only when the run is recorded. A run
whose roadmap or task was later deleted or archived still loads, and
`rdm run list --roadmap <slug>` still finds it by the recorded slug.

### Not searchable

Runs are deliberately left out of `rdm search` and its `--type` filter: they
have no prose body, and their fields are ids and timestamps, which fuzzy text
search has nothing useful to match. Find them with
`rdm run list --roadmap <slug>` (or `--task <slug>`) instead.

## `INDEX.md`

rdm no longer generates `INDEX.md` files. The `rdm index` command, and the
per-mutation regeneration that used to run alongside it, have both been
removed — see [`docs/index-removal.md`](index-removal.md) for the decision
and its rationale. For a browsable snapshot of the plan repo, run:

```bash
rdm list --format markdown
```

An `INDEX.md` left over from before this removal (or one you write and track
by hand) is an ordinary user file to rdm: `rdm status`, `rdm commit`, and
`rdm discard` treat it exactly like any other tracked path, and a conflict on
it merges and resolves the same way any other markdown file's conflict does.

### Legacy merge-driver cleanup

Earlier versions of rdm configured a custom `rdm-index` git merge driver, in
two halves: `merge=rdm-index` lines in the worktree's `.gitattributes`, and a
matching `[merge "rdm-index"]` section in the repo-local `.git/config`. Both
are retired (independently of, and before, the `INDEX.md` generation removal
above). What happens to an existing repo that still carries them:

- The tracked `.gitattributes` lines are **left alone**. That file is yours —
  you may have added your own rules to it — and a `merge=rdm-index` attribute
  naming a driver that is not configured is inert: git falls back to its
  built-in three-way merge, with proper conflict markers and nothing on stderr.
  Delete the lines if you like; you do not have to.
- The `[merge "rdm-index"]` section in `.git/config` is **yours to remove**.
  rdm does not touch `.git/config` at all. Remove it once, by hand:

  ```bash
  git config --remove-section merge.rdm-index
  ```

  Do it before your next merge if your `.gitattributes` still maps `INDEX.md`
  to the driver. The driver command no longer exists, and git treats a failing
  merge driver as a conflict resolved to your own side, unmodified and
  unmarked — so a mapped path can lose the incoming rows silently.

## Dates

All dates use ISO 8601 format: `YYYY-MM-DD` (e.g., `2026-03-14`). Dates are stored without timezone information.

## General Notes

- **Slugs** are used as directory and file names. They should be lowercase, hyphen-separated identifiers (e.g., `fix-barrel-nulls`, `two-way-players`).
- **`task`** and **`src`** are reserved prefixes and cannot be used as roadmap slugs.
- The markdown body in any file is free-form — `rdm` preserves it exactly as written. Use whatever markdown structure works for your team.
