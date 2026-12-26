# rdm

rdm is a CLI for managing project roadmaps, phases, and tasks. Use these instructions to interact with plan data exclusively through the rdm CLI.

## Setup

The plan repo location is set via `RDM_ROOT` environment variable or `--root` flag. The project is specified with `{proj_flag}` (or set `RDM_PROJECT` env var, or configure `default_project` in `rdm.toml`).

## Discovering work

```bash
rdm tag list {proj_flag}                   # list every tag in use, with counts
rdm roadmap list {proj_flag}              # list all roadmaps with progress
rdm roadmap list {proj_flag} --tag auth    # list roadmaps carrying tag "auth"
rdm task list {proj_flag}                  # list open/in-progress tasks
rdm task list {proj_flag} --status all     # list all tasks including done
rdm task list {proj_flag} --tag bug        # list open tasks carrying tag "bug"
rdm task list {proj_flag} --tag bug --tag ui  # ANDs across tags — must carry every listed tag
```

`--tag` is repeatable on `roadmap list`, `task list`, the top-level `rdm list`,
and `search` (each extra flag narrows further; matching is exact and
case-sensitive). Passing no `--tag` at all imposes no tag constraint. When any
listed item carries tags, list output gains a trailing `Tags` column — or, for
the default `roadmap list` view, a ` [tags: a, b]` suffix on each tagged line.

## Reading details

```bash
rdm roadmap show <slug> {proj_flag}          # show roadmap with phases and body
rdm phase list --roadmap <slug> {proj_flag}  # list phases with numbers and statuses
rdm phase show <stem-or-number> --roadmap <slug> {proj_flag}  # show phase details
rdm task show <slug> {proj_flag}             # show task details
```

Add `--no-body` to any `show` command to suppress body content when you only need metadata.
Add `--at <sha>` to any `show` command to read the body as it was at a specific git revision; metadata still reflects the current state, and the SHA is surfaced in the output as a `Revision:` line (text/markdown) or a `revision` field (JSON).
Add `--numbered` to `roadmap`/`phase`/`task`/`plan show` to print only the body, each line prefixed with its 1-based number (`cat -n` style) — the numbering `review comment --line` anchors to. It composes with `--at`.

`rdm info --format json` reports what rdm actually resolved for the current environment in one call — `{root, project, default_branch, default_format}`, each following the CLI's real precedence chain — useful when discovering the plan repo location without scraping `rdm config list` or reading `rdm.toml` directly.

## Searching

When looking for specific items by keyword, **prefer `rdm search` over listing and manually scanning results**. `rdm search` is fuzzy (typo-tolerant) and matches against titles and bodies. Tags are a hard pre-filter — combine them to narrow results.

```bash
rdm search auth {proj_flag}                  # find items mentioning "auth"
rdm search index --type task {proj_flag}     # find only tasks matching "index"
rdm search search --status in-progress {proj_flag}  # find in-progress items
rdm search auth --format json {proj_flag}    # structured output for chaining
rdm search "" --tag bug {proj_flag}          # list every item carrying tag "bug"
rdm search auth --tag bug --tag ui {proj_flag}  # ANDs across tags — must carry every listed tag
```

Available filters: `--type` (roadmap|phase|task|review), `--status` (e.g., done, in-progress, open), `--tag <name>` (repeatable, AND), `--limit` (default 20), `--format` (text|json).

## Updating status

Always pass `--no-edit` to prevent the CLI from opening an interactive editor, which will hang in a non-interactive agent context.

```bash
rdm phase update <stem-or-number> --status done --no-edit --roadmap <slug> {proj_flag}
rdm task update <slug> --status done --no-edit {proj_flag}
```

`--status reviewed` can optionally be gated on real plan and change-review records plus a clean worktree — a repo-only `gates.reviewed` config flag, default off. When enabled, moving an item to `reviewed` requires a passing review; an audited `--override-gate "<reason>"` is available as an escape hatch, intended for a human operator, never a routine bypass.

A project can configure a verification command to run against implementation (the `dispatch.verify` config key, set plan-repo-wide or per project with `rdm config set dispatch.verify <cmd> --project <p>`). `rdm verify resolve {proj_flag}` prints the command configured for that project, or `unresolved`; `rdm verify run --item <item> --format json {proj_flag}` runs it in that item's worktree.

## Committing changes

Every mutating command (`roadmap`/`phase`/`task`/`review` create, update, delete, and friends) only **stages** its change to disk — it never commits to git on its own. Land your staged changes explicitly:

```bash
rdm status                                   # show what YOU changed (path + change kind)
rdm commit -m "feat(plan): describe the batch"  # land this session's changeset as one commit
rdm discard --force                          # discard this session's changes (irreversible)
```

**These three commands are scoped to your own session's changeset, not to the whole plan repo.** A changeset is the set of paths *this* session wrote. `rdm commit` lands exactly those paths — another session working in the same plan repo at the same time never has its uncommitted work swept into your commit, and `rdm discard --force` normally cannot destroy it either. The one exception is a path you *both* touched: if the content there no longer matches what you last wrote (or a path you deleted has been recreated), `rdm discard` leaves that one path exactly as it is and reports it on a `skipped:` line rather than clobbering it — everything else in your changeset still discards normally. `rdm status` lists your own edits and reports any paths belonging to another changeset on a separate trailing line so they are visible but clearly not yours to land.

Batching still applies, and is now safer than before: prefer batching related mutations (e.g. a roadmap plus all its phases, or a status update plus its follow-on task) into a single `rdm commit` rather than committing after every individual command. `rdm status`, `rdm commit`, and `rdm discard` take no `--project` flag — a changeset can span projects.

Your session identity is resolved automatically and survives across separate `rdm` invocations, so an ordinary batch of commands shares one changeset with no setup. Set `RDM_SESSION=<id>` to pin it explicitly. If you are running under an agent harness that starts a fresh shell for every tool call and publishes no session id of its own, that automatic resolution has nothing to key on and each command becomes its own changeset — `rdm commit` says so and names the fix: export `RDM_HARNESS_SESSION_ID=<stable per-session id>` once, before any rdm command. Inspect and recover with:

```bash
rdm session id                               # this session's changeset id
rdm session list                             # every changeset on disk, orphans flagged
rdm session journal                          # the exact paths this changeset has journaled
rdm commit --changeset <id>                  # land an orphaned changeset (recovery path)
rdm commit --all                             # land the whole working tree, every session's work
rdm status --all                             # view the whole working tree, not just yours
```

If `rdm commit` reports `Nothing in this session's changeset to commit.` while the tree is dirty, the listed paths fall into two distinct groups, printed separately: paths that belong to a different changeset (use `rdm session list` to find its id, then `rdm commit --changeset <id>`), and paths that are not attributed to any changeset at all — a write outside rdm, or dirt from before session-scoped commits — for which the only recovery is `rdm commit --all` (there is no owning changeset id to target). Reads are never scoped — `rdm task show`, `rdm search`, and every other read see the whole working tree, including other sessions' uncommitted items.

## Document reviews

Reviews are structured feedback on a roadmap, phase, task, or implementation-plan document, or on a source-repo change. A review targets `roadmap/<slug>`, `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`, `plan/<slug>`, or `change/<head-sha>`, and moves `draft` → `submitted` (with a verdict: `approve`, `request-changes`, or `comment`) → `addressed` or `dismissed`.

```bash
rdm review start --on task/<slug> --no-edit {proj_flag}          # start a draft; prints the review id
rdm review comment <review-id> --quote "exact text" --body "Feedback." --no-edit {proj_flag}
rdm review comment <review-id> --line 12-14 --body "Feedback on lines 12-14." --no-edit {proj_flag}
rdm review comment <review-id> --body "Whole-document feedback." --no-edit {proj_flag}
rdm review submit <review-id> --verdict request-changes --no-edit {proj_flag}
rdm review requests {proj_flag}                                  # the work queue: submitted reviews requesting changes
rdm review show <review-id> --format json {proj_flag}            # full anchors + resolution states, one call
rdm review update <review-id> --comment 1 --status addressed --applied-commit <sha> --reply "Fixed." {proj_flag}
rdm review update <review-id> --state addressed {proj_flag}      # close once every comment is resolved
rdm review list --state submitted {proj_flag}                    # filter by --on/--state/--verdict/--author/--mine/--open-comments; newest first
```

Key mechanics:

- `--quote` must match the document text **exactly**; it is located in the document as it was when the review started (`created_commit`), so quoting stays valid even after the document is edited. If the quote appears more than once, the error lists every occurrence — re-run with `--occurrence <n>` (1-based), or pass `--near-line <n>` to pick the occurrence whose first line is nearest line `n` (of the document at `created_commit`, or on a change review of `--path` at the reviewed head), the earlier one on a tie; a quote that occurs once ignores it. `--near-line` and `--occurrence` are mutually exclusive.
- `--line <start>[-<end>]` (instead of `--quote`) anchors to 1-based body lines of the document as it was at `created_commit`; rdm captures their text itself. Copy the numbers from `show --numbered --at <created_commit>` (the review's `created_commit` is in `review show --format json`). Lines are never remapped: once the document changes, the comment reads as `drifted` and still shows the captured text. A range past the end is refused (`--on-anchor-failure whole-document` stores it anchorless as `line-out-of-range`). Not valid on a `change/` review.
- On a roadmap review, `--doc phase/<stem-or-number>` points a comment at one of the roadmap's phases.
- `rdm review show` reports each comment's anchor as `resolved`, `drifted` (the document changed since the review), or `unresolved`. In JSON, drifted ranges index the `created_commit` version of the body — read it with `--at <created_commit>` — never the current one.
- **Acting on a review (the agent loop)**: `rdm review requests` → for each comment, make the change → `rdm review update <id> --comment <n> --status addressed --applied-commit <sha> --reply "..."` (or `--status wont-fix --reply "why"`) → `rdm review update <id> --state addressed`. The `rdm-revise` skill automates this loop end to end, including drifted-anchor clarification replies.
- A `change/<sha>` review (or `change/HEAD`, run from inside a source checkout, which resolves to the current HEAD commit) reviews code rather than a document: comments anchor into the source repo with `--path <repo-relative path> --quote "exact text"`, restricted to the hunks the change touches.
- Searching review text: `rdm search <query> --type review {proj_flag}` matches summaries and comment bodies.

## Creating items

Always pass `--no-edit` to suppress the interactive editor.

```bash
rdm roadmap create <slug> --title "Title" --body "Summary." --tags bug,ui --no-edit {proj_flag}
rdm phase create <slug> --title "Title" --number <n> --body "Details." --tags audit --no-edit --roadmap <slug> {proj_flag}
rdm task create <slug> --title "Title" --body "Description." --tags bug --no-edit {proj_flag}
rdm task update <slug> --add-tag bug --remove-tag ui --no-edit {proj_flag}  # edit tags in place; others kept
```

For `phase create`, the slug is the phase's file name (`<slug>.md`) and its stem; the number is only its `phase:` field. A slug of `roadmap`, a number, or one starting `phase-<n>-` is refused. Existing `phase-<n>-<slug>` stems keep resolving, and a legacy-spelled identifier such as `phase-2-hook-commit-bug` also finds a bare `hook-commit-bug` phase.

### Reorganizing phases

None of these renames a file or breaks a link or review target; numbers shift, stems never do:

```bash
rdm phase create <slug> --title "Title" --number <n> --no-edit --roadmap <slug> {proj_flag}  # inserts at <n>, shifting later phases
rdm phase renumber <stem-or-number> --to <n> --roadmap <slug> {proj_flag}  # move one phase
rdm phase renumber --order <stem> <stem> ... --roadmap <slug> {proj_flag}  # set the whole order: every phase once
rdm phase split <stem-or-number> --slug <new> --title "Title" --body "New phase body." [--source-body "Rest of the source."] [--before] --no-edit --roadmap <slug> {proj_flag}
```

`phase split` refuses a `done` or `wont-fix` phase. To divide an oversized phase, split it rather than removing and recreating phases.

`--tags` is comma-separated. Pass `--tags ""` (or omit it) for no tags. On `update`, `--tags` replaces the existing list. To change individual tags on `update`, use `--add-tag <tag>` and `--remove-tag <tag>` instead (each repeatable and comma-separated; not combinable with `--tags`): they apply to the item's current list, removals first, and leave every tag they don't name — a reserved tag such as `depends-unlanded` included — in place. Removing the last tag leaves the item with none. rdm normalizes every tag list it writes: elements are trimmed, empty ones dropped and duplicates removed.

**Always pass `--tags` when you create** a roadmap, phase, or task — untagged items are invisible to tag-filtered queries. To retro-fit a tag later, use `--add-tag <tag>` on `update`; `--tags` would replace the whole list.

## Tagging convention

- Tag at create time, not later: every `roadmap create` / `phase create` / `task create` should carry at least one `--tags` value, so the item is discoverable from the moment it exists.
- Tag work to make it findable across roadmaps, phases, and tasks (e.g. all auth-related items get `auth`).
- Use lowercase kebab-case (`bug`, `auth`, `tech-debt`).
- Suggested starting vocabulary (suggestions, not a closed set — rdm does not validate tags):
  - `bug` (defect in existing behavior)
  - `enhancement` (new capability or improvement)
  - `cli` (rdm-cli surface)
  - `core` (rdm-core library)
  - `server` (HTTP server surface)
  - `web-ui` (browser UI)
  - `docs` (documentation)

  Combine freely (e.g. `--tags bug,cli`); prefer a project-specific tag that already exists over a new one.
- Before inventing a new tag, run `rdm tag list {proj_flag}` to see every tag already in use with its item count, and reuse a match. Tags are compared verbatim — `CLI` and `cli` are different tags.

## Body content

Use `--body` for inline content. `--body` is **authoritative**: when you pass it, rdm uses the value verbatim and ignores stdin. This includes backticks, em-dashes, curly quotes, and other Unicode/punctuation — none of it triggers stdin reads or hangs.

On **`create`**, multiline content may instead be piped via stdin (do not also pass `--body` — stdin is ignored when `--body` is present):

```bash
rdm task create <slug> --title "Title" --no-edit {proj_flag} <<'EOF'
Multi-line body content goes here.

It supports full Markdown.
EOF
```

On **`update`** (`roadmap`/`phase`/`task`), the body is set **only** via `--body` — stdin is never read, so a tags-only or status-only update can't hang on an open pipe. `update` does **not** accept a piped-stdin body (a heredoc is silently ignored). To pass multiline body content on an update, capture it into a shell variable with a quoted heredoc — which keeps backticks, `$`, and punctuation literal — then pass `--body`:

```bash
body=$(cat <<'EOF'
Multi-line body content goes here.

It supports full Markdown.
EOF
)
rdm task update <slug> --body "$body" --no-edit {proj_flag}
```

To intentionally empty an existing body on `phase update`, `task update`, or `roadmap update`, pass `--clear-body` (mutually exclusive with `--body`). Passing `--body ""` against a non-empty body is rejected to prevent silent clobber from a truncated heredoc or empty command substitution.

## Linking

Bodies can carry `rdm:` links — write them as ordinary Markdown links, e.g. `[the auth roadmap](rdm:roadmap/auth)`. There are six item-link forms; the first four use the same identifiers as `review --on` (a review target additionally accepts `change/<head-sha>`, but a change is a source-repo diff, not a plan-repo document, so it is not a linkable item form — link the commit with `rdm:src@<sha>`, or code at it with `rdm:src/<path>@<sha>`, instead):

- `rdm:roadmap/<slug>`
- `rdm:phase/<roadmap-slug>/<stem-or-number>`
- `rdm:task/<slug>`
- `rdm:plan/<slug>`
- `rdm:review/<id>`
- `rdm:run/<id>`

And one pinned code-link form, for pointing at a specific file (and optionally a revision and either a line range or, in a markdown file, a heading) in the project's source repository:

- `rdm:src/<path>[@<rev>][#Lstart[-Lend]]` — e.g. `rdm:src/rdm-kernel/src/link.rs@a1b2c3d#L42-L58`
- `rdm:src/<path>.md[@<rev>]#<heading>` — e.g. `rdm:src/docs/guide.md#getting-started`; `<heading>` is the heading's GitHub slug (lowercase, spaces as `-`, punctuation dropped)

And a commit form, for pointing at a whole commit in the source repository:

- `rdm:src@<sha>` — e.g. `rdm:src@a1b2c3d`; takes a 7–64 character hex SHA (never a branch or tag name) and no `#` line range or heading

```bash
rdm link check {proj_flag}                       # validate every rdm: link in the project (CI-friendly, nonzero on anything broken)
rdm link check --on task/<slug> {proj_flag}      # scope the check to one document
rdm link list --on phase/<slug>/<stem> {proj_flag}  # a document's outgoing links, resolved
rdm link resolve rdm:task/fix-login {proj_flag}  # resolve a single URI given on the command line
rdm backlinks task/fix-login {proj_flag}         # documents that reference this item
rdm backlinks rdm:src@<sha> {proj_flag}          # reviews and documents that reference this commit
rdm backlinks rdm:src/<path>[@<rev>][#L<a>-L<b>] {proj_flag}  # review comments and documents annotating this code (any revision unless @rev)
rdm backlinks 'rdm:src/<path>.md#<heading>' {proj_flag}  # the same for one heading of a markdown file
```

Rules:

- Use exact slugs and stems as printed by rdm — never invent or paraphrase one. Run `rdm search <topic> {proj_flag}` first if you're not sure an item exists yet.
- Pin a code link with the revision from `git rev-parse HEAD` in the source repo, or omit `@rev` inside a phase or task body to let it fall back to that item's own stamped `commit` field once one is recorded.
- Before finalizing a body edit, run `rdm link check --on <ref> {proj_flag}` (e.g. `--on task/<slug>` or `--on phase/<roadmap-slug>/<stem>`) and treat a nonzero exit as a blocking issue — a dangling item link, or a code link whose path or heading doesn't exist at its pinned revision — to fix before proceeding. A commit link whose SHA isn't found in the source checkout is reported but does not make the exit nonzero.

## Token spend

`rdm cost` reports the tokens a Claude Code session spent, per model and per token class, with a per-source breakdown (main session, `Agent` subagents, Workflow agents). It reads Claude Code's local transcripts under `$CLAUDE_CONFIG_DIR/projects` (default `~/.claude/projects`), is read-only, needs no plan repo or `--project`, and reports tokens only.

```bash
rdm cost --session <uuid>                 # one session
rdm cost --workflow-run <wf_id>           # only that Workflow run's agents
rdm cost                                  # the current session (CLAUDE_CODE_SESSION_ID)
rdm cost --session <uuid> --format json   # the full report; warnings are inside it
rdm cost report --roadmap <slug> {proj_flag}   # a roadmap's runs joined to spend: per phase, overhead, unattributed
```

Unlike bare `rdm cost`, `rdm cost report` reads the plan repo: it joins the roadmap's run records (below) to their sessions by time window and reports totals, tokens by class, attempts and wall clock per phase, run overhead, itemised unattributed spend, and the runs that were not counted, in whole or in part.

## Model profiles

`rdm model resolve <step>` prints the model a dispatch step (`plan`, `implement`, `review-find`, `review-verify`, …) runs on; `--format json` adds the reasoning effort. Name the agent you run in with `--host claude|codex|pi`; without it both commands answer for `claude`. The values come from `[models]` in `rdm.toml`, for example `[models.profiles.pi.medium]`, with built-in defaults underneath.

```bash
rdm model resolve implement --host pi --format json   # one step's model and effort
rdm model show --host pi                              # the whole table for a host
```

## Run records

A run record (`projects/<project>/runs/<id>.md`) notes what an autonomous-lane run drove, in which sessions, and each dispatched unit's time window and outcome. `rdm run record` prints only the new id, so capture it; it stores the raw `CLAUDE_CODE_SESSION_ID` (or `--session-uuid`) and the CLI's own timestamps. A host that notes the sessions of a run itself names them in `RDM_RUN_SESSION_UUIDS`, and each command that writes to the run adds the new ones.

```bash
id=$(rdm run record --driver autopilot --roadmap <slug> {proj_flag})   # or --driver dispatch-phase, --task <slug>
rdm run unit-start "$id" --unit <stem-or-number> {proj_flag}           # before dispatching a unit (task runs: --unit <task-slug>)
rdm run unit-end "$id" --outcome reviewed {proj_flag}                 # after it returns; pairs with the open unit-start
rdm run close "$id" --stop-reason "all phases reviewed" {proj_flag}   # --status abandoned marks an interrupted run
rdm run list --roadmap <slug> {proj_flag}                             # a roadmap's runs; open ones show as incomplete
rdm run show "$id" --format json {proj_flag}                          # units, attempts, windows, outcomes
```

Only one unit is open at a time; re-dispatching a unit records its next attempt. Runs are not searchable with `rdm search` — use `rdm run list`.

## Project guidance

A project's architecture rules, its practices and the facts it takes as given are documents in its source repository. Read the ones that apply before you plan or change anything, and follow them:

```bash
rdm guidance show --stage plan --on phase/<roadmap>/<stem> {proj_flag}   # before planning an item
rdm guidance show --stage implement --path <source-path> {proj_flag}     # before changing these paths; repeat --path
rdm guidance list {proj_flag}                                            # every document, with what each is for
```

A project with no guidance documents gets its `docs/principles.md`, `CLAUDE.md` or `AGENTS.md` from the same commands.

## Citing documents from code

A code comment cites the section of a document that the code implements, by its path from the source repository's root and its heading as GitHub links to it: `docs/landing.md#refuse-a-stale-review`. The rest of the comment says how the code implements it.

```bash
rdm citation to <document>#<heading> {proj_flag}   # the code citing a section; leave #<heading> out for the whole document
rdm citation from <source-path> {proj_flag}        # the sections a file cites
rdm citation list {proj_flag}                      # every citation, the broken ones, and the sections nothing cites
```

When a document describes the behavior you are changing, cite its section where the code decides that behavior or enforces that boundary, and say how. Do not annotate every function, and never add a reference to code to the document. After renaming a heading, run `rdm citation list` once the change is committed: it reads a commit, not the working tree, and lists the citations that no longer resolve.

## Planning workflow

### Before starting work

Run `rdm roadmap list {proj_flag}` to see all roadmaps and their progress. Check `rdm task list {proj_flag}` for open tasks. Identify what is in-progress and what comes next before writing any code.

### Implementing a roadmap phase

1. Read the phase: `rdm phase show <stem-or-number> --roadmap <slug> {proj_flag}`
2. Plan your approach and get approval before starting
3. Implement the work described in the phase
4. Once the work has landed on the default branch, mark the phase done, recording the landed commit:
   `rdm phase update <stem-or-number> --status done --commit <sha> --no-edit --roadmap <slug> {proj_flag}`
   **Use the exact roadmap slug and phase stem from the rdm commands above — do NOT invent or paraphrase them.**
5. Check the next phase: `rdm phase list --roadmap <slug> {proj_flag}`

### Completing a task

1. Implement the work described in the task
2. Once the work has landed on the default branch, mark the task done, recording the landed commit:
   `rdm task update <slug> --status done --commit <sha> --no-edit {proj_flag}`
   **Use the exact task slug from the rdm commands above — do NOT invent or paraphrase it.**

### Discovering bugs or side-work

If you encounter a bug or unrelated improvement while working on a phase, do not fix it inline. Create a task instead:

```bash
rdm task create <slug> --title "Description of the issue" --body "Details." --no-edit {proj_flag}
```

This keeps the current phase focused and ensures nothing is forgotten.

**Worktree-vs-main hazard:** when you are working inside a shared worktree for a roadmap or task (not `main`), any file or symbol you cite in a new task's body may exist only on that unlanded branch. Describing it as "existing" without qualification is a false premise once checked against `main`. Before filing a side-task from a worktree, check whether the paths/behavior you're citing are on `main` (e.g. if you introduced or modified them in this same roadmap's or task's phases, they are not yet on `main`). If they aren't, tag the new task with the reserved tag `depends-unlanded` and phrase the body as "`<file/behavior>`, introduced by `<roadmap-or-task-worktree-ref>`, not yet on main":

```bash
rdm task create sweep-x --title "..." --body "path/to/file.rs, introduced by roadmap tagging-support, not yet on main. ..." --tags depends-unlanded --no-edit {proj_flag}
```

To change a `depends-unlanded` task's tags later, use `--add-tag`/`--remove-tag` on `update` — they leave `depends-unlanded` in place; `--tags` would replace it.

### When a task grows too complex

If a task becomes large enough to warrant multiple phases, promote it to a roadmap:

```bash
rdm promote <task-slug> --roadmap-slug <new-roadmap-slug> {proj_flag}
```

If the task instead belongs inside an already-existing thematic roadmap, fold it in as a new trailing phase instead of creating a new roadmap:

```bash
rdm promote <task-slug> --into <existing-roadmap-slug> {proj_flag}
```

## Status transitions

Transitions are not enforced — any status can move to any other. The flow
below is the intended review lifecycle, offered as guidance.

### Phase statuses

- `not-started` → `in-progress` — work begins
- `in-progress` → `needs-review` — implementation finalized, awaiting review
- `needs-review` → `reviewed` — review passed, awaiting merge to main
- `needs-review` → `in-progress` — review found changes to make
- `reviewed` → `done` — merged to main (landing marks it done)
- `in-progress` → `done` — work is complete
- `in-progress` → `blocked` — waiting on an external dependency
- `blocked` → `in-progress` — blocker resolved
- `in-progress` → `wont-fix` — decided not to do
- `not-started` → `wont-fix` — decided not to do before starting
- `done` and `wont-fix` are terminal

### Task statuses

- `open` → `in-progress` — work begins
- `in-progress` → `needs-review` — implementation finalized, awaiting review
- `needs-review` → `reviewed` — review passed, awaiting merge to main
- `needs-review` → `in-progress` — review found changes to make
- `reviewed` → `done` — merged to main (landing marks it done)
- `in-progress` → `done` — work is complete
- `in-progress` → `blocked` — waiting on an external dependency
- `blocked` → `in-progress` — blocker resolved
- `in-progress` → `wont-fix` — decided not to do
- `open` → `wont-fix` — decided not to do before starting
- `done` and `wont-fix` are terminal
{command_reference}