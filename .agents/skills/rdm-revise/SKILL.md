---
name: rdm-revise
description: Address requested changes on rdm document reviews with per-comment commit provenance and explicit unresolved feedback.
---

# Revise document feedback

This edits roadmap, phase, or task documents, not implementation code review. Use the configured `RDM_BIN` (the rebuilt development binary in rdm's own repo) or installed `rdm`. Carry the same `RDM_ROOT`, `RDM_PROJECT`, and stable `RDM_SESSION` into each shell call.

```bash
"${RDM_BIN:-rdm}" review requests --format json --project rdm
"${RDM_BIN:-rdm}" review show <review-id> --format json --project rdm
```

Work only the requested review(s). Read the summary first, then each open comment and the complete target document. For roadmap comments, honor a comment's `doc` phase.

A comment written by a plan review starts with header lines, and its `disposition:` line says what to do:

- `confirmed`: a refuter checked it and quotes the passages under `Evidence:`. Fix the document. If you hold that the rule it cites is wrong or does not apply, resolve the comment `wont-fix` with your reason; the next review reads that as a dispute, and a person decides if the rule is still broken.
- `could-not-run`: nobody could check it. Check it by reading, then fix the document or answer with what you found.
- `observation` or `correction`: it holds nothing back. Apply it when the change is small and improves the document; otherwise resolve it `wont-fix` with the reason.
- `gate`: it says why the review escalated or failed. Leave it open for a person.

Leave a comment with a line `Contradicts: the recorded Intent` open, with the question as your reply, unless a person's reply on it already decides it. Do what a comment without such a header asks: a person wrote it. Read one whose header starts with `severity:`, from an older review, the same way.

Interpret anchors as follows:

- Resolved text quote: use the body named by `resolution.body`; `original` refers to `created_commit`, readable with the document's `show --at <sha>`.
- Drifted text quote: ranges index the original body, not current text. Map the intent only when unambiguous.
- Resolved line range (`anchor_type: line-range`): lines `start_line`..`end_line` of the `created_commit` body (`show --numbered --at <sha>` prints that numbering); `snippet` is their text, captured by rdm.
- Drifted line range: the document changed since the review, so the numbers name the `created_commit` body. Read it with `--at <sha>` and map the `snippet` onto current text only when unambiguous.
- Missing, unresolved, or unknown anchor: treat as whole-document feedback.

Apply each requested edit through `roadmap update`, `phase update`, or `task update`, using the full preserved body via `--body` and `--no-edit`; update does not read stdin. Preserve unrelated content and tags. Check `rdm:` links. Commit each comment's document edit separately with `"${RDM_BIN:-rdm}" commit -m "docs(plan): address review comment"`, then capture that plan-repo commit SHA immediately, before updating the review. Inspect `rdm status` first to avoid mixing other changes from your session.

```bash
"${RDM_BIN:-rdm}" review update <review-id> --comment <n> --status addressed --applied-commit <sha> --reply "What changed" --project rdm
```

Every addressed comment needs an actual change and its explicit applied commit: the commit that made the change, in whichever repository it landed (rdm finds which and records it). A pinned `rdm:src/` link always uses a source-repo SHA. Commit review bookkeeping separately before starting the next comment, maintaining one document-edit commit per comment.

If intent or drift is ambiguous, post a clarification reply without a status change; leave the comment open. If a change should not be made, use `--status wont-fix --reply "Reason"`, within the user's scope. Close with `review update <review-id> --state addressed` only when no comments remain open, then commit the bookkeeping. Otherwise leave the review submitted and report outstanding questions. These are document resolution states, not independent implementation-review approval.


