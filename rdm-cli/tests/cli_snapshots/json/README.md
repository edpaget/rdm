# JSON contract snapshots

Editors, scripts and other programs read what `rdm` prints with
`--format json`. The `json` family of the `cli_snapshots` tests records that
output for 38 commands, one snapshot per command, in
`rdm-cli/tests/cli_snapshots/snapshots/json/`. The commands run against a plan
repo built the same way every time, and values that change from run to run are
masked, so the snapshots are the same on every machine and every day.

Every `cargo nextest run` runs the commands again and compares the text they
print with the snapshots. A renamed, reordered, added or removed field, or a
different value, fails the test `json::every_command_prints_its_snapshot`.

## The 38 captured commands

Each command below is captured with `--format json` (or the bare form,
noted) against a hermetic fixture plan repo built by
`rdm-cli/tests/common/seeded_plan.rs` (in a sandboxed temp `HOME`/XDG), with one submitted `request-changes`
review (authored by the fixed `fixture-bot` identity, matching the
fixture's own `GIT_AUTHOR_NAME`/`GIT_AUTHOR_EMAIL` convention, so the
`author` field is reproducible across machines without needing redaction),
one worktree, and one implementation plan seeded on top of the standard
fixture seed. The review, worktree and plan are seeded by the capture
itself rather than by the shared seeded fixture, so `cli_loops::plugin_loop`,
which drives the same fixture, does not see them. See `rdm-cli/tests/cli_snapshots/json/capture.rs` for the exact
invocation of each.

| Snapshot | Command |
| --- | --- |
| `info.snap` | `rdm info --format json --project <proj>` |
| `roadmap-list.snap` | `rdm roadmap list --format json --project <proj>` |
| `roadmap-show.snap` | `rdm roadmap show sample-roadmap --format json --project <proj>` |
| `phase-list.snap` | `rdm phase list --roadmap sample-roadmap --format json --project <proj>` |
| `phase-show.snap` | `rdm phase show 1 --roadmap sample-roadmap --format json --project <proj>` |
| `task-list.snap` | `rdm task list --format json --project <proj>` |
| `task-show.snap` | `rdm task show fixture-task-open --format json --project <proj>` |
| `list.snap` | `rdm list --format json --project <proj>` |
| `search.snap` | `rdm search seed --format json --project <proj>` |
| `next.snap` | `rdm next --roadmap sample-roadmap --format json --project <proj>` |
| `tree.snap` | `rdm tree --format json --project <proj>` |
| `describe.snap` | `rdm describe --format json` (project-independent) |
| `tag-list.snap` | `rdm tag list --format json --project <proj>` |
| `backlog-report.snap` | `rdm backlog report --format json --project <proj>` |
| `model-show.snap` | `rdm model show --format json` (project-independent) |
| `review-list.snap` | `rdm review list --format json --project <proj>` |
| `review-show.snap` | `rdm review show <id> --format json --project <proj>` |
| `review-requests.snap` | `rdm review requests --format json --project <proj>` |
| `worktree-list.snap` | `rdm worktree list --format json` (cwd-derived, no `--project`) |
| `worktree-current.snap` | `rdm worktree current --format json --project <proj>` (cwd-derived, run from inside the seeded worktree — from the bare code repo root it returns `null`; `--project` fills the item's `status`) |
| `worktree-remove.snap` | `rdm worktree remove task/fixture-task-open --format json --project <proj>` (run from the code repo after `worktree list`/`current`; prints the removed worktree) |
| `plan-create.snap` | `rdm plan create fixture-plan --implements task/fixture-task-open --format json --project <proj>` (the seeding call itself; `plan create --format json` prints the created plan) |
| `roadmap-create.snap` | `rdm roadmap create fixture-created-roadmap --title "Fixture Created Roadmap" --body … --no-edit --format json --project <proj>` (captured after every read command, so no read snapshot sees it; prints the created roadmap in the `roadmap show` shape, with `phases: []`) |
| `phase-create.snap` | `rdm phase create created-phase --number 1 --roadmap fixture-created-roadmap --title "Created Phase" --body … --no-edit --format json --project <proj>` (prints the created phase in the `phase show` shape, with its computed `stem` and `phase` number; prev/next, plans and `estimate_snapshot` are omitted) |
| `task-create.snap` | `rdm task create fixture-created-task --title "Fixture Created Task" --body … --no-edit --format json --project <proj>` (prints the created task in the `task show` shape; plans omitted) |
| `plan-show.snap` | `rdm plan show fixture-plan --format json --project <proj>` |
| `plan-list.snap` | `rdm plan list --format json --project <proj>` |
| `verify-resolve.snap` | `rdm verify resolve --format json --project <proj>` |
| `guidance-list.snap` | `rdm guidance list --format json --project <proj>` (captured after the `create` commands, once the code repo holds two guidance documents and is the project's source) |
| `guidance-show.snap` | `rdm guidance show --format json --project <proj>` (the same selection, with each document's `body`) |
| `citation-to.snap` | `rdm citation to docs/landing.md#refuse-a-stale-review --format json --project <proj>` (over the same source repository, which also holds a document and source files citing it) |
| `citation-from.snap` | `rdm citation from src/land.rs --format json --project <proj>` (one citation that names a section, one that is broken) |
| `citation-list.snap` | `rdm citation list --format json --project <proj>` (with the broken citations, the uncited sections, and the files not analysed or read in part) |
| `tour.snap` | `rdm tour --base HEAD~1 --format json --project <proj>` (after one more commit to the source repository: a changed cited function, one whose citation is broken, a changed section no code cites, and a changed file not analysed) |
| `guidance-units.snap` | `rdm guidance units --top 2 --format json --project <proj>` (after yet another commit to the source repository, which adds a second directory the guidance covers: two of four units) |
| `status.snap` | `rdm status --format json` (repo-wide, no `--project`; captured last, against a landed tree: an uncaptured `rdm commit` first lands everything seeded above, then one `task update fixture-task-open --status in-progress` is staged, so the report names only that path; `merge` and `sync` are `null`) |
| `commit.snap` | `rdm commit -m "golden: capture commit" --format json` (repo-wide; lands that staged update under the fixture's fixed `RDM_SESSION`, so `changeset` is stable; `commit` is redacted to `<SHA>`) |
| `discard.snap` | `rdm discard --force --format json` (repo-wide; discards one staged `task update fixture-task-active --status done`, listing it in `restored`) |

## Commands dropped instead of captured

One command accepts `--format json` without a parse error but silently
ignores it and always prints plain human text. Per this phase's own escape
hatch, it is left out of the snapshots and filed as an ordinary rdm
follow-up task instead of captured as if it were JSON:

| Command | Why it's excluded | Follow-up task |
| --- | --- | --- |
| `rdm model resolve` | `run_resolve` in `rdm-cli/src/commands/model.rs` always `println!("{}", policy.resolve(...))` | `golden-json-model-resolve-format` |

## Redaction

`Redactor` (in `rdm-cli/tests/common/redact.rs`) applies exactly these
eight rules, as regular expressions over the raw text so every other byte is preserved, to every captured file, so two captures — on the same machine or
different ones, on the same day or months apart — are byte-identical:

1. **Absolute temp paths** — the fixture's temp root, in both its raw
   `mktemp` form and its OS-canonicalized form (macOS resolves
   `/var/folders/...` to `/private/var/folders/...` in some of rdm's own
   printed output — `rdm info`'s `root` field prints the raw form while
   `rdm worktree add/list/current/remove` print the canonicalized form of the
   *same* directory — so both forms are redacted, longest-first) →
   `<TMPDIR>`.
2. **`created`/`completed`/`updated` calendar date fields** (roadmap/phase/task/
   plan frontmatter, `YYYY-MM-DD`) → `<DATE>`.
3. **Commit-SHA-shaped fields** (`commit`, `applied_commit`,
   `created_commit`, `review_sha`) → `<SHA>`.
4. **Review `created`/`submitted` RFC3339 datetimes** — distinct from rule 2's
   calendar date fields; these carry a full timestamp → `<DATETIME>`.
5. **The review `id` field itself** (`YYYY-MM-DD-HHMM-hex`, volatile by both
   day and run) → `<REVIEW-ID>`. Scoped to the review-id shape so the small,
   stable per-comment integer `id` field is never touched.
6. **The `estimate_snapshot` opaque token** (64 lowercase hex) →
   `<SNAPSHOT>`. It is `content_digest(doc.render())` — a sha256 over the
   phase's *entire* frontmatter and body, including the `created:` date that
   rule 2 redacts at the surface. Redacting the date but not the digest taken
   over it made the snapshot reproducible within a single day and guaranteed to
   drift the next, which is how it actually broke: `phase-show.snap`'s
   `estimate_snapshot` changed with no shape change and no behavior change.
   The rule is scoped to the field name, and
   `json::digest_fields_are_redacted_not_frozen` still asserts the field is
   present and was 64-hex before redaction — only the day-volatile *value* is
   dropped, not the contract that the field exists.
7. **`rdm info`'s running-binary identity** — `version` (the crate semver,
   which moves with every release) → `<VERSION>`, and `binary` (the path of
   the executable under test, which depends on the build directory) →
   `<BINARY>`. Only the values are dropped; the keys stay in the snapshot.
8. **The `revision` of a guidance selection, its units or a citation lookup,
   and a tour's `base` and `head`** — the source commits read, exactly 40
   hex digits → `<REVISION>`. An abbreviated SHA is not redacted, so it would
   show as drift; `json::guidance_citation_and_tour_goldens_name_the_code_repo_commits`
   checks the values themselves.

These eight rules cover the volatile fields of the seeded fixture (temp paths,
dates, commit SHAs, the source revision) plus four categories found
load-bearing: review IDs, review RFC3339 datetimes, digests taken *over* already-redacted volatile
content, and the running binary's version and path. If `rdm-cli/tests/common/redact.rs`'s module comment and this
README ever appear to disagree, trust the code — it is authoritative.

## Accepting an intentional change

A test run never writes a snapshot. When a change to the JSON is intended:

```bash
cargo insta test -p rdm-cli --test cli_snapshots --review -- json::   # look at each difference, accept or reject it
cargo insta test -p rdm-cli --test cli_snapshots --accept -- json::   # accept them all, then read `git diff`
```

Check that every changed field is meant to change, and that a value that
differs from run to run is masked. Then commit the changed `.snap` files with
the change that caused them. A new field needs this too: the comparison is of
the whole text, so an addition fails like any other change.

`docs/guides/dev-harnesses.md` § "Accepting a change in CLI output" covers the rest:
adding a command, and finding the snapshots a removed one leaves behind.
