---
name: rdm-revise
description: Act on document reviews requesting changes — work each comment and drive the review to addressed
allowed-tools:
  - Read
  - Bash
  - Glob
  - Grep
---

Act on submitted document reviews with verdict `request-changes`: work through each comment, apply the requested edits through `rdm` update commands, and drive the review to `addressed`. This is not `rdm-review` (which reviews *implementations*) — this skill acts on *document* reviews of roadmaps, phases, and tasks.

`$ARGUMENTS` may name a specific review id; when empty, work every review in the queue.

**IMPORTANT: This is the rdm source repo. Always run `cargo build` first, then use `./target/debug/rdm` — never bare `rdm`. If you modify any rdm source, `cargo build` again before running it.**

## Steps

### 1. Discover the queue

```bash
./target/debug/rdm review requests --format json --project rdm
```

This lists submitted reviews with verdict `request-changes`. If `$ARGUMENTS` names a review id, work only that review; otherwise work each review in turn.

### 2. Read the review — summary first

```bash
./target/debug/rdm review show <review-id> --format json --project rdm
```

Read the review's summary (`body`) **before** touching any comment: it carries the reviewer's overall intent, and each comment is an instance of that intent, not an isolated request. The JSON also carries, per comment, the stored `anchor` (a tagged union on `anchor_type`) and a computed `resolution`.

### 3. Decide what each open comment asks for, then find its place

A comment written by a plan review starts with header lines. Its `disposition:` line says what the comment is, and so what to do:

| `disposition` | What to do |
|---|---|
| `confirmed` | A refuter checked it and quotes the passages under `Evidence:`. Fix the document. When you hold that the **rule** it cites is wrong, or does not apply here, do not work around it: close the comment `wont-fix` with your reason (step 7). The next review reads that as a dispute, and a person decides if the rule is still broken. |
| `could-not-run` | Nobody could check it. Check it yourself by reading, then fix the document or answer with what you found. |
| `observation`, `correction` | A remark that holds nothing back. Apply it when the change is small and improves the document; otherwise close it `wont-fix` with the reason. |
| `gate` | It says why the review escalated or failed. Leave it open; a person answers it. |

A comment with a line `Contradicts: the recorded Intent` is a person's decision, whatever its disposition: leave it **open** with the question as your reply (step 6), unless a person's reply on it already decides it. A comment with no such header is a person's: do what it asks. One whose header starts with `severity:` is from an older review: read it like a person's.

For each comment with `status: open` that asks for an edit, branch on the anchor to find the place:

- **`anchor_type: text-quote`, `resolution.state: resolved`** — the quoted span was located. `resolution.range_start`/`range_end` index the body version named by `resolution.body`: `original` means the document as of the review's `created_commit` (re-read it with `--at <created_commit>` if needed), `current` means the document at HEAD. Make the targeted edit at that span.
- **`anchor_type: text-quote`, `resolution.state: drifted`** — the document changed since the review; the range indexes the `created_commit` body, and `resolution.quote` is the text the reviewer saw. If you can confidently map the intent onto the current text, edit it and note the drift in your reply. If not, do **not** guess — go to step 6.
- **`anchor_type: line-range`, `resolution.state: resolved`** — lines `start_line`..`end_line` (1-based, as `show --numbered` prints them) of the document as of the review's `created_commit`, and the anchor's `snippet` is their text, captured by rdm. The same lines still read the same, so make the targeted edit there (`show --numbered --at <created_commit>` shows the numbering the reviewer used).
- **`anchor_type: line-range`, `resolution.state: drifted`** — the document changed since the review, so those line numbers name the `created_commit` body, not the current one. Read it with `--at <created_commit>`, and map the `snippet` onto the current text only when that is unambiguous; edit it and note the drift in your reply. If not, do **not** guess — go to step 6.
- **No anchor, `resolution.state: unresolved`, or an unrecognized `anchor_type`** — treat as **whole-document** feedback: read the target document (or the comment's `doc` phase, for roadmap reviews) in full, apply the change in context, and note in your reply that no anchor was resolved.

### 4. Apply the edit and capture the commit

Apply the change through the matching update command (never edit plan files directly). Pass the full revised body with `--body` — `update` does **not** read stdin, so a heredoc is silently ignored. Capture the multiline body into a shell variable with a quoted heredoc (which keeps backticks, `$`, and punctuation literal), then pass `--body "$body"`:

```bash
body=$(cat <<'EOF'
...full revised body...
EOF
)
./target/debug/rdm phase update <stem-or-number> --roadmap <slug> --body "$body" --no-edit --project rdm
# or: ./target/debug/rdm task update <slug> --body "$body" --no-edit --project rdm
# or: ./target/debug/rdm roadmap update <slug> --body "$body" --no-edit --project rdm
```

`--body` is authoritative: rdm takes the value verbatim and never touches stdin.

Each mutation only **stages** the change into this session's changeset — it does not commit. Land it immediately, before moving to the next comment:

```bash
./target/debug/rdm commit -m "docs(plan): address review comment"
```

Then capture the SHA of that commit **immediately, before any review update** (which creates its own commit):

```bash
git -C "$RDM_ROOT" rev-parse HEAD
```

**Commit per comment, not per batch:** `rdm commit` lands *every* change in your own session's changeset as one commit, so if you edited more than one comment's target before committing, that single SHA would no longer identify which comment it resolved. (Scoping keeps another session's work out of your commit; it does not separate your own edits from each other.) Commit after **each** comment's edit, before starting the next, to keep a 1:1 comment→commit provenance trail — do not batch multiple comments' edits for efficiency here.

### 5. Record the resolution

```bash
./target/debug/rdm review update <review-id> --comment <n> --status addressed --applied-commit <sha> --reply "What changed, and whether the anchor resolved (note drift if any)." --project rdm
```

Always pass `--applied-commit` explicitly with the SHA captured in step 4 — never a later HEAD, which may be a review-file-only commit. `--applied-commit` takes the commit that made the change, in whichever repository it landed (the source repo or the plan repo); rdm finds which one holds it and records that on the comment. When the reply cites a specific implementation location the comment was about, use a pinned `rdm:src/<path>@<sha>#Lline` link instead of a bare `file:line` — an `rdm:src/` link always pins a **source-repo** revision (`git rev-parse HEAD` in that checkout), which is not the SHA from step 4 when that commit was a plan-repo document edit; omit `@<sha>` to fall back to the item's own stamped `commit` field when you don't have a source-repo checkout at hand.

### 6. Ambiguous comment, a person's decision, or anchor drifted beyond recovery

Set a reply asking for clarification or for the decision, leave the comment **open** (no `--status`), and continue with the remaining comments:

```bash
./target/debug/rdm review update <review-id> --comment <n> --reply "The quoted text changed since the review — did you mean X or Y?" --project rdm
```

### 7. Won't-fix escape hatch

When a comment should not be acted on, say why and close it without a commit:

```bash
./target/debug/rdm review update <review-id> --comment <n> --status wont-fix --reply "Reasoning for not making this change." --project rdm
```

### 8. Close the review

When **no comments remain open**:

```bash
./target/debug/rdm review update <review-id> --state addressed --project rdm
```

If any comment was left open for clarification or a decision, **leave the review submitted** (the transition would be refused anyway) and report the open comment ids and the questions you asked.

## Guidelines

- The summary is the spec; comments are its instances. Resolve conflicts between a comment and the summary in favor of the reviewer's overall intent, and say so in the reply.
- One comment, one reply: every terminal status (`addressed` or `wont-fix`) must carry a reply explaining the decision.
- Never mark a comment `addressed` without an actual applied change and its commit SHA.
- Unknown `anchor_type` values are expected (written by newer rdm versions) — they are whole-document comments, not errors.
