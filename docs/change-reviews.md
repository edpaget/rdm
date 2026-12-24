# Change reviews (`change/<sha>`)

A design record for rdm's fourth review target: a review of the **code**, not
of a plan-repo document.

A `change/<head-sha>` review lives in the plan repo like every other review,
but its comment anchors point into the project's **source** repository. That
is the whole point — the artifact history then covers the change itself, and
drift detection works on code the way it already works on documents.

## The target

```
rdm review start --on change/<sha>   --project <p>   # an explicit revision
rdm review start --on change/HEAD    --project <p>   # from inside a checkout
```

`ReviewTarget::Change { head, base }`:

- **`head`** is always a full 40-character commit SHA. Whatever the operator
  types — `HEAD`, a branch name, an abbreviated sha — is rev-parsed against
  the source repository *before* anything is stored. Storing the abbreviation
  would make two reviews of the same commit look like different targets.
- **`base`** is the other end of the reviewed range: `--base <rev>` when
  given, otherwise the merge-base of `head` with the project's default branch
  (`project.source.default_branch` → `default_branch` resolved for the
  project: `RDM_DEFAULT_BRANCH` → `[projects.<p>]` → `rdm.toml` → global
  → `main`). **No merge-base is an error naming `--base`**,
  never a silent fallback to the root commit or to `head` itself — either
  would produce an empty diff and make every quote out-of-hunk.
- **`base` is provenance, not identity.** The reference grammar is
  `change/<head>` only, and `ReviewTarget::same_item` compares `head` alone,
  so `rdm review list --on change/<sha>` matches a stored target that also
  carries a base. Derived `PartialEq` would not.
- **A commit that no branch or tag leads to can be reviewed at the command
  line, not over `rdm serve`.** A rebase leaves the reviewed commits like that.
  Over `rdm serve`, a review of such a change can be shown, submitted and
  commented on as a whole, but none can be started and no comment placed in its
  files: the server answers as if the commit were not there, because any other
  answer would tell a client what it holds
  ([`rest-api.md` § "Policy"](rest-api.md#policy)). The command line has no such
  limit.
- The review additionally records `change_branch`: the source-repo branch the
  checkout was on, used only to pick the tip drift is measured against.

This `base` default (merge-base with the default branch, absent an explicit
`--base`) is specific to the `change/<sha>` target. A **`phase/<roadmap>/<stem>`
or `task/<slug>`** target — resolved through `rdm review source --on …`, and
through the same code path the gated `reviewed` write's `--source` binding
uses — has a different default: it prefers the item's recorded `started_head`
(the commit the roadmap or task worktree was at when the item's own work
began, recorded explicitly by `phase update`/`task update --start-commit
<sha>` and exposed by `phase show`/`task show --format json`) over the
merge-base, so a phase implemented in a shared roadmap worktree is reviewed as
its own diff rather than as every earlier phase's changes too. `--base` still
overrides, and with no `started_head` recorded — because nothing has ever
recorded one for this item — it falls back to the merge-base exactly as
`change/<sha>` does, reporting that fallback in the response's `baseNote`
field.

A recorded `started_head` is rev-parsed/verified exactly like an explicit
`--base`, so an unreachable value (e.g. garbage-collected) still fails
closed. But a `started_head` that *does* resolve is additionally checked with
`git merge-base --is-ancestor` against `head`: if the roadmap or task branch
was later rebased onto an advanced default branch, or an earlier commit
amended or rebased, the recorded SHA can still exist as an object while no
longer being an ancestor of the current checkout's HEAD. Reviewing that range
directly (`git diff started_head head`) would silently mix in every change
the default branch picked up, plus reverse diffs of the rewritten commits.
Rather than fail closed there, `review source` falls back to the merge-base
with the default branch — a strict superset of the intended range, safe if
noisier — and names the stale `started_head` and the reason in `baseNote`. An
explicit `--base` is exempt from this check: it was named deliberately, and
is the escape hatch an operator has after history changes. The report has one
more optional field of the same kind: `headMovedFrom`, the pinned
`--expected-head`, present only on a `review source --no-code` report whose
observed `head` differs from it (a code report refuses a moved head instead).

**Who writes `started_head`, and when.** No status transition records it as a
side effect. `phase update`/`task update --start-commit <sha>` is an
explicit, write-once command, independent of `--status` — it may be passed
alone or combined with any status transition in the same call. A second
`--start-commit` against an item that already has a recorded value is
refused, naming the existing value; the original is left untouched. In
practice, the `rdm-dispatch-phase` skill is the one that records it: from the
head it has already pinned for the item, immediately before that item's first
implementer dispatch, skipping when a value is already recorded (a resumed
dispatch, or a phase predating this field). A malformed value (not a full
40-lowercase-hex-character commit SHA) or one that doesn't resolve to a
commit in the item's worktree is refused before any write, naming the
rejected value and — for the existence check — the repository it was checked
against.

`change` is deliberately **not** a link kind. `rdm:change/<sha>` is rejected by
`rdm_kernel::link::parse_in`, over the registry the host assembled (its base,
`rdm_core::vocabulary::base_registry()`, reserves `change`), with a message
pointing at `rdm:src@<sha>` (the commit)
and `rdm:src/<path>@<sha>` (code at it; see [Links](specs/plan-data/links.md)) —
there is no plan-repo document at the other end of a change reference, so
linking one would be a dangling link by construction. This is the single
divergence between `ItemRef`'s link grammar and `ReviewTarget`'s reference
grammar.

## Anchoring

```
rdm review comment <id> --path src/lib.rs --quote "<exact text>" --body "…"
```

The quote is located in that file's content **at the reviewed `head`**, read
from the object database (`git show <rev>:<path>`) rather than from the
working tree — so a dirty checkout, `core.autocrlf`, or a different trailing
newline can never change what an anchor resolves against.

The quote must **overlap at least one hunk** the change touches in that file.
Overlap, not containment: a finding about an edited line *and* its unchanged
neighbour is legitimate and anchors. A quote outside every touched hunk is an
error naming the nearest one; a path the change does not touch at all gets its
own distinct message ("`<path>` is not touched by `<base>..<head>`"), because
a "nearest hunk" that does not exist reads nonsensically.

Duplicate occurrences are picked with `--occurrence <n>` or `--near-line
<line>` (the occurrence whose start line is nearest, the earlier one on a tie),
the same vocabulary as document reviews. The hunk rule applies to the picked
occurrence: when the occurrence nearest the line lies outside every touched
hunk, the anchor is refused as `outside-hunk` even if another occurrence is
inside one.

A `--path` containing `@` or `#` is **refused**. Those are the two characters
the `rdm:src/<path>@<rev>#L<n>` permalink grammar reserves for itself, and
nothing escapes them, so an anchor stored on such a path would render a
permalink that parses back as a shorter path plus a nonsense revision. The
refusal names the offending character. The rule is deliberately minimal:
characters the grammar does not reserve (`?`, `%`, spaces, multi-byte names)
are still accepted. The guarantee it buys is forward-looking — every path the
validator accepts round-trips through `Link::Code` → `to_string()` →
`link::parse` — and it does not retract anchors stored before the check
existed, which still render rather than failing.

The stored anchor is:

```yaml
anchor_type: file-quote
path: src/lib.rs
quote: "fn two_renamed() {}"
occurrence: 1
start_line: 2
end_line: 2
```

A `change/` review has no plan-repo document body, so `--line` (the
document-review line-range anchor, see
[Review comments](specs/plan-data/review-comments.md#anchors)) is **refused** on it in either
`--on-anchor-failure` mode; anchor code with `--path`/`--quote`.

**Deliberately no `prefix`/`suffix`.** A review file lives in the plan repo,
and "nothing beyond the quote the reviewer chose is embedded" is only
*literally* true if no surrounding context is copied in. Disambiguation
therefore uses `occurrence` plus the recorded line range instead. The line
range also makes the permalink derivable with no checkout present.

## Degraded and whole-document comments

A comment with no anchor says why, in three stored fields (format and
compatibility rule: [Review comments](specs/plan-data/review-comments.md#fields)):

- `anchor_state` — `whole-document` for a comment written without a quote on
  purpose, otherwise the reason a wanted anchor was lost (`quote-not-found`,
  `ambiguous`, `occurrence-out-of-range`, `outside-hunk`, `path-missing`,
  `path-not-a-file`, `path-not-linkable`, `head-not-in-source`,
  `start-fallback`). The vocabulary is one Rust enum,
  `rdm_core::model::AnchorState`.
- `intended_path` — the source file the comment was about, when it named one.
- `document` — the plan-repo document the comment is about, when it is about
  one rather than about source (see
  [Comments about a plan document](#comments-about-a-plan-document)).

A comment added with neither an anchor nor a reason is stamped
`whole-document` by core, not by the caller. An absent field on an older
comment reads as `not-recorded`, never as `whole-document`.

A writer that dropped an anchor itself records why:

```
rdm review comment <id> --anchor-state outside-hunk --intended-path src/lib.rs --body "…"
```

`--intended-path` alone is a deliberate whole-file comment
(`whole-document` plus the path). Both flags conflict with `--quote`, and an
unknown `--anchor-state` is refused with the list of accepted values.

### Comments about a plan document

A code review raises findings that are not about source at all: a criterion in
the phase document is worded so it cannot be checked, the task body has a stale
sentence, the implementation plan names a file that does not exist. Such a
comment stays on the change review, and says which document it is about:

```
rdm review comment <id> --document phase/auth/2 --body "…"
rdm review comment <id> --document plan/auth-login --body "…"
```

`--document <ref>` takes `phase/<roadmap>/<stem-or-number>`, `task/<slug>`,
`plan/<slug>` or `roadmap/<slug>`. A phase number is stored as its stem. The
comment is stored whole-document (`anchor_state: whole-document`) with
`document: rdm:<kind>/<id>`. It is a deliberate comment about that document,
not a lost anchor, so it is not counted in `anchors_degraded`.

Core refuses it when the review does not target a change (a plan-document
review's comments are already about its document; on a roadmap review use
`--doc phase/<stem-or-number>`), when it is combined with an anchor, an
intended path or a lost-anchor `--anchor-state`, when the ref is a `change/`
ref, and when the named roadmap, phase, task or plan does not exist. The flag
conflicts with `--quote`, `--path`, `--line`, `--intended-path` and
`--on-anchor-failure`. Core checks that the document exists; it does not try to
prove the document belongs to the reviewed change. Setting an anchor on the
comment later clears its `document`.

The fix for such a comment is a plan-repo commit, which `review update
--applied-commit` accepts on a change review (see
[Commit references are links](#commit-references-are-links)).

### The degraded-anchor count

`rdm review show <id> --format json` reports `anchors_degraded`: the number of
comments with no anchor whose stored `anchor_state` is anything but
`whole-document`. It is always present (`0` when none) and is derived on read,
so it is correct for every existing review. A comment with no recorded state
(written before `anchor_state` existed) is not counted. The human views print
`Anchors degraded: <n>` in the metadata block when the count is above zero.

The count is how a reader sees that anchors were lost. Nothing writes a comment
to say so, and so nothing extra has to be resolved before the review can close.

### The fall-back mode

```
rdm review comment <id> --path src/lib.rs --quote "<text>" \
  --on-anchor-failure whole-document --body "…"
```

`--on-anchor-failure whole-document` asks core to derive the anchor and, when
it **refuses** it, store the comment without one instead of failing: the
refusal's reason goes into `anchor_state` and the requested `--path` (when it
normalizes to a linkable repo-relative path) into `intended_path`. The command
exits 0 either way. With `--format json` it prints the stored comment:

```
{"review_id":"…","comment_id":4,"anchored":true}
```

and, when the anchor was refused, that comment inside the document that
carries the refusal as a warning:

```
{"output":{"review_id":"…","comment_id":3,"anchored":false,"anchor_state":"outside-hunk","intended_path":"src/lib.rs"},"warnings":[{"code":"reviews.anchor-refused","message":"anchor refused (<refusal>); stored whole-document"}]}
```

The text formats print the `Added comment <n> to review '<id>'` sentence, with
the stored anchor state (and intended path) when the anchor was lost, and the
refusal on stderr as one
`warning: anchor refused (<refusal>); stored whole-document` line. The
comment's own fields are built from stored values, so text a caller supplied
(the quote) never appears in them. The default, `--on-anchor-failure refuse`,
keeps the historical behavior.

Only the anchor refusals map to a reason:

| Core error | `anchor_state` |
|------------|----------------|
| `QuoteNotFound` | `quote-not-found` |
| `QuoteAmbiguous` | `ambiguous` |
| `QuoteOccurrenceOutOfRange` | `occurrence-out-of-range` |
| `QuoteOutsideChangedHunks` | `outside-hunk` |
| `ChangePathNotInRevision` | `path-missing` |
| `ChangePathNotAFile` | `path-not-a-file` |
| `ChangePathNotLinkable` | `path-not-linkable` |
| `ChangeHeadNotInSource` | `head-not-in-source` |
| `LineRangeOutOfRange` | `line-out-of-range` |

Everything else still fails the command in fall-back mode: the usage errors
(`--quote` without `--path` and the like), store and IO errors, a submitted
review, a source repository that cannot be queried, and source *discovery*
failing — which is environmental and review-wide, and which `review start`
already required to succeed. The mapping and the fall-back live in core
(`rdm_ext_reviews::ops::{anchor_refusal_reason, add_comment_with_anchor}`), because
only core knows its own refusal variants. `POST
/projects/<p>/reviews/<id>/comments` accepts the same optional `anchor_state`,
`intended_path` and `document` fields; an unknown `anchor_state` is a 422
naming the accepted values, and an unparsable `document` is a 422. Its `line`
field is `--line` (see
[`rest-api.md`](rest-api.md#review-comments)).

## The coarsest true target

`rdm_ext_reviews::comment_target::comment_target` turns one stored comment into the
most specific thing it can honestly link to — the single answer reverse lookup
and per-comment links build on. For a `change/` review with head `H`:

| Comment | Target | `level` |
|---------|--------|---------|
| a stored `document` | `rdm:<kind>/<id>` (that document) | `plan-item` |
| `file-quote` anchor whose path is a file at `H` | `rdm:src/<path>@H#L<a>-L<b>` | `range` |
| anchorless, `intended_path` a file at `H` | `rdm:src/<path>@H` | `file` |
| anything else (no intended path, a path absent at `H`, an anchor on a directory or submodule) | `rdm:src@H` | `commit` |

The first row is checked first and consults no source repository: a comment
that stores the document it is about targets that document, with reason
`whole-document`, never `unverified`. It is the same `plan-item` level a
plan-document review's comments have, so triage matches on one level for "this
comment is about a plan-repo document". Because it is not a `commit`-level
target, `rdm backlinks rdm:src@H` does not list it.

A plan-document review (roadmap, phase, task, plan) always targets the item
itself — a roadmap review comment scoped to a phase targets that phase — because
there is no source commit to fall back to.

Every coarser target carries its reason: the stored `anchor_state`
(deliberately whole-document, or the recorded persist/run-time reason), the
read-time ineligibility note (the same text as `unresolved_reason`: a
directory, a submodule, or a path absent at `H`), or **not recorded** for a
legacy anchorless comment.

**A target is never inferred from the change's diff.** A comment with no
anchor and no intended path lands on the commit even when the change touches a
single file; guessing the file from the diff would state something the
comment never said.

**Existence is checked fail-open.** When the checkout does not contain `H`, or
git cannot answer, the range or file rung is kept and marked `unverified`: the
range was verified when it was written, and `H` is immutable. A malformed
stored identity skips every source query and is treated the same way. With
**no source repository at all** (discovery fails, rdm-server has no local
`source.repo`, or a build without git) the same holds: a comment with an
intended path targets that file, `unverified`; an anchored one keeps its
range, `unverified`; anything else targets the commit. Targets are head-pinned,
so when `H` resolves but the drift **tip** does not, existence at `H` is still
checked and the answer is not marked `unverified` — only drift resolution
degrades, with its usual source note.

### Every comment carries a link

`rdm review show`, `rdm review list` and `rdm review requests` with
`--format json`, and rdm-server's review resource, give **every** comment of
every review kind a `target` object — whole-document, degraded, legacy and
plan-document comments included:

| Field | Presence | Meaning |
|-------|----------|---------|
| `link` | always | The target as an `rdm:` link `rdm link resolve` accepts: `rdm:src/<path>@H#L…`, `rdm:src/<path>@H`, `rdm:src@H`, or the plan item's `rdm:<kind>/…` |
| `level` | always | `range`, `file`, `commit` or `plan-item` (`plan-item` on a change review means the comment stores a `document`) |
| `reason` | when coarser than an intact anchor | The stored `anchor_state` (`whole-document`, `outside-hunk`, `path-missing`, …), `not-recorded`, or `ineligible` |
| `reason_note` | with `reason: "ineligible"` only | The read-time ineligibility note |
| `unverified` | always | `true` when the rung was chosen fail-open |

The vocabulary is `rdm backlinks --format json`'s, so one reader handles both.
A deliberately whole-document comment and a lost anchor differ by
`target.reason` (`whole-document` vs. e.g. `outside-hunk` or `path-missing`),
never by a null.

Two more keys came with document comments and the degraded count:

| Key | Where | Presence | Meaning |
|-----|-------|----------|---------|
| `document` | each comment | when one is stored | The plan-repo document the comment is about, as `rdm:<kind>/<id>`; `target.link` is the same link |
| `anchors_degraded` | the review | always | How many comments lost their anchor (`0` when none) |

**Reverse lookup consumes it.** `rdm backlinks rdm:src/<path>` returns the
`range`- and `file`-level comments on that path, and `rdm backlinks
src@<sha>` returns the `commit`-level comments of the review whose head is
that commit — so a comment is found by exactly the query its target names.
See [Code annotations](specs/plan-data/code-annotations.md).

**The web UI shows it.** Its annotations page shows each comment's
level, and both it and every detail page's Reviews section label an anchorless
comment by its reason: "Whole document" (or "Whole file …") for a deliberate
one, "Anchor lost: <reason>" with a warning marker for a lost one, and "Anchor
not recorded" for a legacy one — both surfaces call
`rdm_ext_reviews::ops::resolve_review`, so the reason is core's, never re-derived by
the server.

## Resolution: resolved / drifted / unresolved

`rdm review show` resolves each anchor against a **tip**, chosen by
`rdm_ext_reviews::change::resolve_drift_tip` — the single implementation of that
policy, which every consumer delegates to rather than re-deriving:

| `TipOrigin` | when | tip |
|---|---|---|
| `StampedBranch` | the review's stamped `change_branch` still resolves | that branch's **current** sha |
| `BranchGone` | a branch was stamped but no longer resolves (renamed, deleted, never pushed) | the repository's `HEAD` |
| `NoBranchStamp` | the review was started on a detached HEAD, so nothing was stamped | the repository's `HEAD` |

`StampedBranch` deliberately takes the branch's *current* sha rather than
the review's recorded `head`: drift is measured against where the branch is
now, so a force-moved branch re-points the tip. Two failure modes are
distinct, and neither falls back silently:

- Nothing resolvable at all — no branch, and an unborn `HEAD` — is
  `Error::ChangeTipUnresolvable`.
- A **source-repository failure** (git missing, or the adapter's
  option-shaped-operand guard `Error::InvalidChangeRevisionInput` firing
  before any subprocess) is *propagated*. A source that cannot answer must
  not silently change what drift is measured against; the caller degrades
  explicitly (see "The degrade rule") instead of quietly measuring against
  a different revision.

The resolution states:

| state | meaning |
|---|---|
| `resolved` | the path exists at the tip, it holds at least as many occurrences of the quote as `head` did, **and** one of them still sits between the same neighbouring lines the anchored occurrence sat between at `head` |
| `drifted` | the path exists at the tip but one of those two conditions fails |
| `unresolved` | the path is gone at the tip (or the comment has no anchor) |

A path lookup at the review's `head` has **three** possible outcomes, not two,
and they are reported apart:

| lookup | reported as |
|---|---|
| the reviewed commit is not in this checkout | a **source note** (`source_verification_skipped`); no per-comment reason |
| the commit is here but the path is not | a per-comment `unresolved_reason`: "`<path>` no longer exists at `<head>`" |
| the path names a directory or a submodule | a per-comment `unresolved_reason` naming which |

The first row is the third cause of a skip, alongside "no checkout reachable"
and "no resolvable HEAD". It exists because reporting an unreachable commit as
a missing *path* was a confidently false statement: the file is present in
every checkout that has the commit, and the remedy is environmental (fetch the
branch, or point `source.repo` at the right checkout) rather than anything
about the path. `rdm_ext_reviews::change::change_anchor_ineligibility` therefore maps
that case to `None`, widening the same carve-out it already made for a
source-repository failure.

The test is *occurrence identity* — neither a plain substring search nor a
bare count. It is a two-clause disjunction, evaluated in this order:

1. **Count.** When a file holds the same text twice and the author edits
   exactly the occurrence the reviewer anchored to, the surviving other copy
   would satisfy a `contains` check and the comment would read "still true"
   although the line it named is gone. Requiring the tip to retain at least
   as many occurrences as `head` had reports that as drift.
2. **Line window.** A count alone is still fooled by a single commit that
   edits the anchored occurrence away *and* adds a fresh copy of the same
   text elsewhere: the count is unchanged, yet the anchor is genuinely
   drifted. So the tip must also hold an occurrence whose immediately
   neighbouring lines are the ones the anchored occurrence sat between at
   `head`.

The window is neighbour-based rather than positional, so code that merely
*moved with its neighbours* still reads as resolved — the reviewer's words
are still true of it. Neighbours that do not exist head-side (the quote is at
the start or end of the file) are not compared, and a quote whose
line-extended span is the whole file degenerates to the count clause alone
rather than reporting permanent drift. The anchored occurrence's own line is
not compared byte for byte either: it already carries the quote, so an edit
*beside* the quote on the same line — a trailing comment, say — is not drift.

Because clause 1 is the first term and is unchanged, clause 2 can only ever
*add* drift detections: no anchor that a pure count reports as drifted can
start reporting resolved.

The reported byte range always indexes the **head-side** content, matching
`Resolution::Original`'s "the body the reviewer saw" contract.

## Permalinks

Each anchored comment carries a head-pinned permalink:

```
rdm:src/<path>@<head>#L<start>[-L<end>]
```

emitted as `source_link` in `rdm review show --format json` and under each
comment in the human/markdown renderers. It is derived from the **anchor
alone**, so it renders with no source checkout present, and it is exactly the
grammar `rdm link resolve` accepts. A single-line span emits `#L7`, not
`#L7-L7`.

`source_link` keeps this range-only meaning: it is absent on whole-document and
degraded comments. The total link — present on every comment — is
`target.link` (see [Every comment carries a link](#every-comment-carries-a-link)).

## Commit references are links

A change review stores two source-repository commits on its target — `head`
and `base` — and a comment of any review can record an `applied_commit` that
lives in the source repository. `rdm review show --format json` emits each as
an `rdm:src@<sha>` commit link alongside the raw value:

| key | where | derived from |
|---|---|---|
| `head_link` | top level | `target.head` |
| `base_link` | top level, when `base` is recorded | `target.base` |
| `applied_commit_link` | each comment whose `applied_commit_repo` is `source` | `comments[].applied_commit` |
| `applied_commit_repo` | each comment, when it has an `applied_commit` | the stored `applied_commit_repo`, else the target kind |

Each is exactly what `rdm link resolve` accepts (kind `commit`). The raw
`target.head`/`target.base`/`applied_commit` stay beside them unchanged, and
rdm-server's review JSON carries the same keys. The human and markdown
renderers are unchanged.

### Decision: derived on read, not stored

The on-disk review format does not change. `head`, `base` and `applied_commit`
stay raw SHAs, and rdm derives the link from them whenever it reads a review.
One helper (`rdm_ext_reviews::model::Review::commit_refs`) does the
derivation, and every consumer calls it: `review show` JSON, `link check`, and
`backlinks`.

1. **The stored format is a documented, validated contract.**
   [Review file](specs/plan-data/review-file.md#targets) documents `head` and `base` as full
   commits of 40 characters, and every load enforces that
   (`ReviewTarget::validate_stored_identity`). `ReviewTarget::same_item` and the
   `change/<head>` reference grammar compare the raw `head` too. Storing
   `rdm:src@<sha>` instead would make loading, identity and the grammar each
   accept two spellings, need a migration for every review already on disk,
   and break older binaries — the published plugin's agents, or an older
   rdm-server reading a newer file, would fail validation.
2. **Storing adds no information.** The link is a pure function of the stored
   SHA and the review's target kind. The precedent is `source_link` (see
   [Permalinks](#permalinks)), already derived from the anchor alone and never
   stored.
3. **The plan-repo exclusion is a read-time rule.** An `applied_commit` that
   lives in the plan repo is not a source commit and gets no link. Which
   repository a commit lives in is the comment's stored `applied_commit_repo`;
   a record written before that field existed has none, and reads as the
   repository its review's target kind implies (source for `change/`, plan for
   every other kind). Deriving keeps the rule in one place and applies it to
   reviews already on disk.
4. **The counter-precedent was considered.** `implements` *is* stored as
   `rdm:plan/<slug>`. It is a reference the operator chooses at creation, and
   its field was new when it got that shape — nothing had to be migrated.
   Neither point holds for `head`, `base` or `applied_commit`.

Consequence: reviews written before this existed load and check unchanged.

### Which values become links

- **`head` and `base`: only a `change/<sha>` review.** No other review kind
  has them.
- **`applied_commit`: only a source-repository commit, on any review kind.**
  `review update --applied-commit <sha>` looks for the commit in the
  repository the review's target kind implies (source for `change/`, the plan
  repo otherwise), then in the other one, and records where it found it as
  `applied_commit_repo` (`source` or `plan`). A source commit gets an
  `applied_commit_link` — also on a roadmap, phase, task or plan review, when
  the finding was fixed in code. A plan-repo commit never does — also on a
  change review, when the finding was fixed by editing a plan document:
  `link check` never verifies or reports it, and `rdm backlinks
  rdm:src@<sha>` never matches it. There is no link form for a plan-repo
  commit; it is reported as the SHA plus `applied_commit_repo: "plan"`. A SHA
  found in neither repository is refused, naming both places looked. Only a
  SHA is looked for in the second repository: a name such as `HEAD` or a
  branch means a different commit in each, so it resolves in the first
  repository or is refused.
- **Only commit-shaped values.** A value becomes a link only if
  `rdm:src@<value>` parses (7–64 hex characters). `head` and `base` always do.
  A legacy `applied_commit` that is not — e.g. `HEAD`, written before the value
  was validated — keeps its raw JSON value and gets no link. It is not
  reported, because it was never written as a link. An abbreviated hex value
  is kept as written.

### `link check` and `backlinks`

A project-wide `rdm link check` verifies each derived link in the source
checkout exactly like an `rdm:src@<sha>` written in a body (see
[Link resolution](specs/plan-data/link-resolution.md#checking)): a commit the checkout does not have is
listed under `unresolved_commits`, is reported, and never fails the check.
Such an entry names the review, the comment when there is one, and the
`field` (`head`, `base` or `applied_commit`) in place of a byte range; the
text report prints it as `review/<id>#comment-2 [applied_commit]`. A review
stamps no commit, so there is no `containing_commit` fallback. `link check
--on` cannot name a review, so this coverage is project-wide only.

`rdm backlinks rdm:src@<sha>` (or `src@<sha>`, abbreviated or full) resolves
the SHA in the source checkout, then lists the reviews whose `head`, `base`
or source-repository `applied_commit` name that commit, as structural
`[head]`/`[base]`/`[applied_commit]` entries, alongside every body that links
it and the commit-level comments of a review whose head it is. `rdm backlinks
rdm:src/<path>` answers the same question for a file; both are described in
[Code annotations](specs/plan-data/code-annotations.md).

## The degrade rule

The **read** path degrades, the **write** path does not.

With no source repository reachable (running from an unrelated cwd,
`source.repo` unset or gone, a checkout that does not contain the reviewed
commit, a build without the `git` feature), `rdm review show` still prints the
review: every change comment comes back `unresolved` and a
`source_verification_skipped` note says why — the precedent `rdm link check`'s
`path_verification_skipped` established. Permalinks still render, because they
need no checkout. A skip still leaves every comment a `target`, marked
`unverified` where existence was not checked.

**A skip never sets a per-comment `unresolved_reason`.** The two channels answer
different questions: the source note says verification could not run, while
`unresolved_reason` says *this* anchor is itself invalid (its path is a
directory, a submodule, or absent at a head the checkout does have). Putting an
environmental cause in the per-comment channel would dress a skip up as a
verdict about the reviewer's quote, so the one is never used for the other, and
a comment is never `unresolved` with **both** channels empty.

The rule holds on **every** read surface, not just the CLI. `GET
/projects/<p>/reviews/<id>` and the HTML review section both resolve through the
same `rdm_ext_reviews::ops::resolve_review` pass, against the project's
configured local `source.repo`; when that does not resolve they set
`source_verification_skipped` to a note naming the server and the cause. They
previously reported every change-review comment `unresolved` with both channels
null — indistinguishable from anchors that genuinely no longer resolve, and
contradicting what `rdm review show --format json` said about the same file.

`rdm review comment --path` fails loudly in the same situations (or, under
`--on-anchor-failure whole-document`, stores the comment unanchored with the
refusal recorded as its `anchor_state` — see
[the fall-back mode](#the-fall-back-mode)). An anchor
that was never checked against real content would silently mislead every
later reader — and a checkout lacking the reviewed commit is reported as
exactly that (`Error::ChangeHeadNotInSource`), never as a missing path.

## `implements`: linking the change to its plan

A change review records `implements: rdm:plan/<slug>`. Explicitly:

```
rdm review start --on change/HEAD --implements rdm:plan/<slug>
```

or inferred, when omitted, from the worktree the command runs in: the item
that checkout maps to must have **exactly one** `approved` plan. Zero and
many are both actionable errors naming `--implements` (many lists every
candidate). A roadmap-level worktree has no single item to look plans up for,
so it errors rather than guessing across the roadmap's phases.

Inference is restricted to `approved` plans; an **explicit** `--implements` is
accepted whatever the named plan's status, because the operator asked for it.
The two rules are different on purpose.

Surfaced two ways:

- `rdm plan show --format json` gains `change_reviews[]`, kept **distinct**
  from the existing `reviews[]` (reviews *on* the plan document). Merging them
  would make the plan's own verdict summary meaningless.
- `rdm backlinks phase/<roadmap>/<stem>` reaches the change reviews through
  the plan, as structural `implements` backlinks tagged with `via`. Depth is
  fixed at **one hop** and stays that way: following a second level would make
  output depend on chain length and could revisit a document. Duplicates
  (two plans implementing one phase, a superseding plan) are emitted once.
  The reviewed commits themselves are reachable the other way round, with
  `rdm backlinks rdm:src@<sha>` — see
  [Commit references are links](#commit-references-are-links).

## Recorded guidance (`--guidance`)

```
rdm review start --on change/HEAD --guidance "$(rdm guidance list … --format json)" --project <p>
```

A review of any target can record the project [guidance](guidance.md) it was
judged by. `--guidance` takes the JSON `rdm guidance list` printed, and the
review keeps its `revision` and each document's `path`; every other key is
ignored. JSON that does not parse, a revision that is not a full 40-character
SHA, and a document without a path are refused, and no review is started. The
record is written once and never changed. `rdm review show` prints it as a
`Guidance` line, and as `guidance: { revision, documents }` with
`--format json`.

## Follow-up reviews (`--follows`)

```
rdm review start --on change/HEAD --follows <review-id> --project <p>
```

A change review can declare the earlier change review it **follows**. A
follow-up reviews only what was committed after that review: its range is
`followed.head..head`. It exists for the common case where an approving
review left comments, triage fixed them in new commits, and the only thing
left unreviewed is that delta.

**What the record holds.** The follow-up's frontmatter carries
`follows: <review-id>`, and its `target.base` is the followed review's head.
Both are written once, when the review is started, and never changed. The
base is not chosen by the caller: `create_review` stamps it from the followed
review itself and overwrites anything passed in, and `--base` cannot be
combined with `--follows`. A review with no `follows` is unchanged in every
respect, and review files written before the field existed load and
re-serialize without it.

**The ancestry rule.** The followed review's head must be an ancestor of the
new head, or "the commits since that review" is not a range of this change.
That happens when the reviewed commit was amended or rebased away, or the
branch was reset. `rdm_ext_reviews::change::resolve_follow_up_target` proves it with
the read-only port: the merge base of the two heads must be the followed
head. Any other merge base, and no merge base at all (unrelated history, a
shallow clone, a checkout that does not contain the followed head), is
refused with `Error::ChangeFollowUpNotAncestor`, which names the followed
review and both heads and says to start a full review without `--follows`.
This is the only place ancestry is checked; the `reviewed` gate re-checks the
recorded continuity instead (see
[`core-enforced-gates.md`](core-enforced-gates.md) § "Follow-up chains").

**The empty range.** A follow-up whose head *is* the followed review's head
covers no commits and is refused (`Error::ChangeFollowUpEmptyRange`): nothing
was committed, so the followed review's verdict already stands at that head.

**`implements` is inherited.** A follow-up implements the plan the followed
review implements, so `--implements` can be omitted and nothing is inferred
from the worktree. Passing `--implements` is allowed only when it names that
same plan; a different one, or any plan when the followed review implements
none, is refused with `Error::ReviewFollowsImplementsMismatch` naming both.
Every review in a chain therefore implements one plan, which is what stops a
follow-up from standing on another item's full review in a shared roadmap
worktree.

**Only structure is judged at start.** `--follows` is refused on a target
that is not `change/` (`Error::ReviewFollowsNotApplicable`), for an id that
names no review (`Error::ReviewNotFound`), and for a review that does not
review a change (`Error::ReviewFollowsNotAChange`). The followed review's
verdict and state are *not* judged: following a `request-changes` review, or
one still `submitted`, is recorded truthfully. Whether such a chain can
approve anything is the gate's decision: a followed review that requested
changes counts when the follow-up at HEAD checked everything that held the
work back again (next section).

**What is reported.** `rdm review show --format json` (and `review list`,
`review requests`, `review start --format json`, and rdm-server's review
detail, which share the serializer) carries `follows` with the followed
review's id; the base is the ordinary `target.base` and `base_link`. The text
and markdown outputs print `Follows: <id>` after `Base:`. The server's review
resource adds a `follows` link to the followed review.

A follow-up is otherwise an ordinary change review: comments anchor into its
own range, so a quote must fall inside a hunk of `followed.head..head`.

**How the review engine produces one.** The `rdm-wf-review-refute-fix` engine
takes the earlier review as `prior: { review, verdict, head, implements, gating, reviews }`,
`gating` being what `rdm review gating` printed and `reviews` the `change_reviews`
that `rdm plan show --format json` printed for every plan of the item, and decides
the re-review itself. It counts the item's fix rounds from `reviews`. When commits were made since that review, and it approved or its gating
comments can be checked again, the run is a follow-up: one dedicated reviewer
reads the range `prior.head..head` and the followed review's comments (through
`rdm review show <prior.review> --format json`, which it runs itself), and the
refuters check the item's gating findings again. The returned persist script
starts the review with `--follows <prior.review>`, one `--rechecked` for each
gating comment that was checked again, and no `--base`. `rdm-dispatch-phase`
makes that call after triage, so a triage round that fixed comments ends with a
follow-up on record instead of a second full review. A review that approved the
current head needs none. A full review runs after a new plan, after an escalated
review, when HEAD did not move after a request for changes, and when the prior
review's gating comments are missing or not the engine's own. The engine side is
in
[`workflow-schemas.md`](workflow-schemas.md) § "Source-bound standalone code
review".

## Gating comments (`--gating`, `--rechecked`)

```
rdm review comment <review-id> --gating --body "..." --project <p>
rdm review gating --on phase/<roadmap>/<stem-or-number> --project <p>
rdm review start --on change/HEAD --follows <review-id> --rechecked <links> --project <p>
```

A comment written with `--gating` holds the change back until a later review
has checked it again. The mark says what a `request-changes` verdict was about,
as opposed to the remarks beside it. It is set when the comment is written and
never changed: resolving the comment does not remove it. `--gating` is refused
on a review that is not of a change (`Error::CommentGatingNotApplicable`).
The review engine does not mark a small finding that it let through because two
or more fix rounds came before the review, so no later review checks that comment
again.

`rdm review gating --on <item>` lists the gating comments of a phase or task,
whatever became of them. It reads the same reviews as `rdm review settled`
([below](#settled-findings-rdm-review-settled)): every change review of the
item through every one of its plans, superseded ones included, oldest first.
A `draft` counts for nothing, because its comments hold nothing back before it is
submitted. With `--format json` it is an array of
`{ comment, change, status, body, reply }`, where `reply` is absent when the
comment has none. `--no-body` leaves out the body and the reply. An item with
none prints `No gating comments.`, or an empty array in JSON.

A follow-up records the gating comments it checked again with `--rechecked`,
which takes their links (`rdm:review/<id>#c<n>`), repeated or separated by
commas. They may be on any earlier review, not only the one it follows: after
several rounds the follow-up at HEAD names the gating comments of all the
reviews behind it. The list is written when the review is started and never
changed. It is refused without `--follows`
(`Error::ReviewRecheckedWithoutFollows`), for a value that is no link to a
review comment (`Error::ReviewRecheckedInvalidLink`), and for a review or a
comment that does not exist.

`rdm review show --format json` carries `gating: true` on such a comment and
`rechecked` on the review, each absent otherwise. As text, `[gating]` is in the
comment's heading and `Rechecked:` follows `Follows:`. The `reviewed` gate reads
both; see [`core-enforced-gates.md`](core-enforced-gates.md#follow-up-chains).

## Settled findings (`rdm review settled`)

```
rdm review settled --on phase/<roadmap>/<stem-or-number> --project <p>
rdm review settled --on task/<slug> --project <p>
```

Prints the findings already decided on a phase or task: every comment resolved
`wont-fix` on one of its change reviews, with the reply that settled it. A
comment that is open or `addressed` is not listed, and the review's own state
does not matter: the comment's status is the decision.

A `wont-fix` comment without a reply, or with a blank one, is not listed either:
nothing says why it was closed, so there is no decision to repeat. The review
pipeline closes that way the findings it recorded but did not act on, because a
refuter did not find what they claim.

**Which reviews are the item's.** A change review belongs to the item whose
implementation plan it records in `implements`. Every plan of the item counts,
whatever its status, so what was settled under a plan is still listed after
another plan superseded it. Reviews of another item on the same roadmap branch
implement other plans and are never included. A follow-up review is included,
because it inherits its plan. A review of the plan document or of the item
itself is not a change review, and a change review that records no plan belongs
to no item; neither is listed.

**The output.** One entry per comment, from the oldest review to the newest and
in comment order within one. As text, each entry is headed by the comment's link
(`rdm:review/<id>#c<n>`, which `rdm link resolve` accepts), followed by the
change it was made on, its body and its reply. With `--format json` it is an
array of `{ comment, change, body, reply }`, where `change` is `change/<sha>`.
`--no-body` leaves out the body
and the reply. No anchor is resolved, so no source checkout is needed.

An item with nothing settled prints `No settled findings.` (an empty array in
JSON). So does an item that does not exist, whether it is named by a slug, a
stem or a phase number: `--on` is only compared with the items plans implement,
as `rdm plan list --implements` compares it. A reference to anything but a phase
or a task is refused.

## Listing reviews with open comments (`--open-comments`)

`rdm review list --open-comments` keeps only the reviews that hold at least
one **open** comment: one whose status is neither `addressed` nor `wont-fix`.
A review whose comments are all resolved is left out, and so is a review with
no comments. It works on every review kind and combines with the other
filters as an AND, so

```bash
rdm review list --on plan/<slug> --open-comments --format json
```

returns the reviews of that plan that still have something to resolve. The
output is the ordinary review list: each review's `comments[].status` says
which of its comments are the open ones.

The filter does not look at the review's state, so a `draft` or a `dismissed`
review with unresolved comments is listed too. Add `--state submitted` to
keep to reviews that can be closed with `review update <id> --state
addressed`. `rdm-dispatch-phase` reads an approved plan's reviews this way
(`--state submitted --verdict approve --open-comments`) to hand their open
comments to the implementer and to resolve them before it writes `reviewed`;
see [`autonomous-loop.md`](autonomous-loop.md).

## The never-write-the-source-repo invariant

Every source-repo read routes through `rdm_kernel::source::SourceRepo`, a port
with **reads only**: `rev_parse` (resolve a revision — `HEAD` included),
`read_at` (what a path holds at a revision: a file with its bytes, a
directory, a submodule, or which miss occurred), `list_at` (the files
beneath a directory at a revision, or which miss occurred), `unified_diff`, and
`location`, a label for error messages rather than a read. Change reviews
need two further read-only queries the port cannot express, so they live on
`ChangeSource`, the port's history extension in the kernel source module
(`rdm-kernel/src/source.rs`, re-exported as `rdm_ext_reviews::change::ChangeSource`):
`merge_base` (a review's default base, and a follow-up's ancestry) and
`current_branch` (the branch a review records). Only `review start` reaches
for them. There is no write method on either, and there never should be: the
invariant is enforced by the ports' shape, not by discipline at each call
site.

`rdm-git`'s `GitSourceRepo` is the production implementation of both. It
answers `rev_parse` and `read_at` in rdm's own process, from the git object
database, and keeps each file it has read for the rest of the command, so
locating a comment starts no `git`. For the rest, and for a revision
expression, a missing object of a partial clone or a whole repository it
cannot read itself (one with SHA-256 object names, say), it spawns only
`rev-parse`, `merge-base`, `ls-tree`, `cat-file` and `diff`; that allow-list
is asserted directly over the argv each method builds.
`rdm-core`'s own `MemorySourceRepo` is the in-memory implementation the pure
anchoring logic in `rdm_ext_reviews::change` is unit-tested against, so every
correctness-critical rule is testable with no process spawned.

`rdm review list` and `rdm review requests` do not locate comments when they
print text, a table or markdown, which show no positions. Their JSON output,
`rdm op call`, `rdm serve` and a call from another extension always do.

## Source discovery

Two commands ask the same question — "is the checkout I am standing in the
project's configured source repository?" — and they used to answer it with
two hand-written ladders in `rdm-cli`. An audit confirmed the two genuinely
**disagree**, in exactly three of the eight environments below (E2, E4, E6a),
and that the disagreement is intentional rather than drift:

- `rdm review --on change/…` pins content. It must name a source or refuse,
  so it may leave the cwd for a configured local directory. `rdm review
  source` and the `--source` binding of `phase update` / `task update` are
  `ConfiguredLocal` consumers too: they list the registered checkouts of the
  repository this selects, so they answer the same from any working
  directory.
- `rdm link check` is a lint that fails open. It never verifies against a
  repository the operator is not standing in; every other environment is a
  documented skip, reported as `path_verification_skipped`.

So `rdm_core::source_select::select_source` owns the **classification** of
the environment, while its `SourceFallback` parameter
(`ConfiguredLocal` / `CwdOnly`) carries exactly that difference in
**disposition**. Collapsing the two into one ladder — the fix the original
allegation implied — would erase link check's fail-open skip, so it was
explicitly refused.

| Environment | `ConfiguredLocal` (change review) | `CwdOnly` (link check) |
|---|---|---|
| E1 matching checkout | `ReadCwdCheckout` | `ReadCwdCheckout` |
| E2 mismatching checkout + configured LOCAL source | `ReadConfiguredLocal` | `Unavailable(CheckoutIsNotConfiguredSource)` |
| E3 mismatching checkout + configured REMOTE source | `Unavailable(CheckoutIsNotConfiguredSource)` | `Unavailable(CheckoutIsNotConfiguredSource)` |
| E4 no checkout + configured LOCAL source | `ReadConfiguredLocal` | `Unavailable(NotInCheckout)` |
| E5 no checkout + configured REMOTE source | `Unavailable(ConfiguredSourceNotLocal)` | `Unavailable(NotInCheckout)` |
| E6a in a checkout that is NOT the plan repo, NO source configured | `ReadCwdCheckout` | `Unavailable(NoSourceConfigured)` |
| E6b in the PLAN REPO itself, NO source configured | `Unavailable(CheckoutIsPlanRepo)` | `Unavailable(NoSourceConfigured)` |
| E7 no checkout, NO source configured | `Unavailable(NoCheckoutAndNoSource)` | `Unavailable(NoCheckoutAndNoSource)` |

E6a, E6b and E7 are distinct environments with distinct causes and are never
collapsed into one row, even where two causes happen to share a message.
The same eight row labels appear in `select_source`'s rustdoc and in its
table-driven unit test, which pins the row count at sixteen cells and
asserts that E2, E4 and E6a *differ* between the two consumers — so a later
attempt to unify the ladders fails loudly instead of silently erasing the
skip.

**E6b** is the one environment where change review refuses a checkout it is
standing in. Standing in the plan repo with no `source.repo` configured used to
read the *plan repo* as the source: `change/HEAD` pinned the plan repo's own
HEAD, the merge base of that HEAD against the plan repo's own default branch was
that same HEAD, and rdm silently recorded a review of plan data as though it
were the project's code. The refusal names both ways out:

```
the current directory is the plan repo, not a source checkout — run this from
the project's source checkout, or set `source.repo` in its project.md
```

The guard is deliberately scoped to `configured: None`. An operator who
explicitly points a project's `source.repo` *at* the plan repo has named that
choice, and E1/E2 keep working unchanged. Identity is compared through
`discover_project_repo` on **both** sides, canonicalized — never by matching the
raw `RDM_ROOT` string — so a plan root nested inside its git repository, a
symlinked root, and a plan repo opened through a linked worktree all compare
correctly.

A related refusal lives one step later, in `resolve_change_target`: a **derived**
base that resolves to the same commit as the head is an empty reviewed range,
refused as `Error::ChangeEmptyReviewedRange`. Only a derived base — an explicit
`--base <head>` is a supported shape (an intentionally code-free review, and the
root commit of an orphan branch that has no merge base at all), so the guard
never fires on one.

### Identity root vs. read root

The classifier is handed only booleans, never a path, and that is
load-bearing. `rdm_git::worktree::discover_project_repo` deliberately
answers with the repository's **main working tree**, which is the right
answer for *identity* (is this checkout the project's source?) and the wrong
one to *read* through: for a linked worktree, reading it would make
`change/HEAD` pin main's HEAD and stamp `main` as the change branch instead
of the worktree's own. The adapter therefore keeps two differently named
values — the **identity root** (only ever the left-hand side of
`repo_matches_source`) and the **read root** (the cwd) — and
`SourceSelection::ReadCwdCheckout` names the cwd and nothing else.
`rdm link check` reads through the cwd for the same reason; that is
behavior-preserving, because every revision it resolves is a shared ref or
SHA rather than a per-worktree HEAD.

Regressions: `cli_review_change.rs::change_review_in_a_linked_worktree_pins_that_worktrees_head_not_main`,
`::change_review_falls_back_to_the_configured_local_source_while_link_check_skips`,
and `cli_link.rs::check_from_a_linked_worktree_of_the_configured_source_still_verifies`.

## Where the code lives

Every rule below — target pinning, base derivation, anchor derivation, anchor
resolution, `--implements` resolution — is a **domain** rule and lives in
core, taking `&impl SourceRepo` so it is unit-testable against
`MemorySourceRepo` with no process spawned and no temp repository on disk.
The CLI's share is only what is genuinely environmental: deciding *which*
checkout to read, asking the cwd which worktree it is, and formatting output.

| concern | module |
|---|---|
| the read-only port + test double | `rdm-kernel/src/source.rs` |
| the history extension (`ChangeSource`) | `rdm-kernel/src/source.rs`, re-exported as `rdm_ext_reviews::change::ChangeSource` |
| its change-review test double (`MemoryChangeSource`) | `rdm-core/src/change.rs` |
| hunk parsing, anchoring, resolution, permalinks | `rdm-core/src/change.rs` |
| target pinning (`resolve_change_target`) and anchor derivation (`derive_change_anchor`) | `rdm-core/src/change.rs` |
| a follow-up's target and its ancestry rule (`resolve_follow_up_target`) | `rdm-core/src/change.rs` |
| a follow-up's stamped base and inherited plan (`create_review`, `followed_review_head`) | `rdm-core/src/ops/reviews.rs` |
| the follow-up chain the `reviewed` gate walks | `rdm-ext-gates/src/gate.rs` |
| the default branch the merge base is taken against (`source_default_branch`) | `rdm-extkit/src/lib.rs` (`status`) |
| `--implements` parsing and single-approved-plan inference | `rdm-ext-reviews/src/ops.rs` |
| the git implementation | `rdm-git/src/source.rs` |
| the drift-tip ladder (`resolve_drift_tip`) | `rdm-core/src/change.rs` |
| which repository to read, as a pure decision (`select_source`) + locator identity | `rdm-core/src/source_select.rs` |
| the environmental half of discovery: cwd, checkout lookup, `is_dir`, `origin` remote, plan-repo identity | `rdm-cli/src/source_repo.rs` |
| the whole read-path degrade ladder and its note strings (`resolve_change_review`) | `rdm-core/src/change.rs` |
| the review operations and their views (the generated `rdm review` commands) | `rdm-ext-reviews/src/extension.rs`, `rdm-ext-reviews/src/display.rs` |
| the server's discovery: **configured-local only**, structurally cwd-blind | `rdm-server/src/source_repo.rs` |
| the REST + HTML read surfaces, both routed through `resolve_change_review` | `rdm-ext-web/src/pages/reviews.rs`, `rdm-ext-web/src/review_views.rs` |

Every failure mode above is a matchable `rdm_core::Error` variant rather than
a formatted string, so the server layer maps them onto its own status codes
without re-deriving the rule (`rdm-server/src/problem.rs`).

The degrade ladder lives in core rather than in `rdm-cli` for a concrete
reason: while it was ~90 lines of CLI-side policy, `rdm-server` could not reach
it, and so reported every change-review comment `unresolved` with no note.
Anything that is *policy about how to degrade* belongs beside the rules it
degrades; only checkout discovery differs between the surfaces, and each keeps
its own (the CLI reads the cwd, the server reads only a configured local
directory).

Integration coverage: `rdm-cli/tests/cli_review_change.rs` (real temp git
source repo + real temp plan repo), `rdm-cli/tests/web/change_reviews.rs` (the
REST and HTML surfaces against a real temp source repo, including the
never-`unresolved`-with-a-null-note invariant) and `rdm-cli/tests/workflow_review/persist.rs`
(the review core's emitted persist ladder run under a real shell against the
real binary, for document targets; the change-target ladder is exercised by
`rdm-cli/tests/workflow_review/driver.rs`, e.g.
`driver::persist_ladder_records_change_review_anchors`).
