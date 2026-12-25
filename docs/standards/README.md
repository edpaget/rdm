---
title: Index of the standards
kind: practice
stages: [plan, implement, review]
scope: ["docs/standards/"]
---

# Standards

How rdm is built. Each document here is a [guidance document](../specs/review/guidance-documents.md): its frontmatter says at which stage and for which paths it applies, and reviews cite its rules by anchor.

Print the ones that apply to what you are about to change:

```bash
"$RDM_BIN" guidance show --stage implement --path rdm-core/src/lib.rs --project rdm
```

## The code

| Document | What it is for | Anchors |
|---|---|---|
| [Layering](layering.md) | Which crate a rule, a type or an output format belongs in, and what each crate may depend on | `PRINCIPLE-1` |
| [Storage and locks](storage.md) | How plan data is read and written, and the order of locks | `PRINCIPLE-3` |
| [Interaction layers](adapters.md) | What the CLI and the server may do themselves | `PRINCIPLE-2` |
| [The HTTP boundary](http.md) | The formats the server answers in | `PRINCIPLE-11` |
| [Plan documents and statuses](documents.md) | How plan documents and their statuses are represented | `PRINCIPLE-6`, `PRINCIPLE-7` |
| [Error handling](errors.md) | Error enums, their messages, and how they map to HTTP | `PRINCIPLE-5` |
| [Rust code](rust.md) | Panics, printing, running git, optional features | `RUST-1`, `RUST-2`, `RUST-3`, `RUST-7` |
| [Comments and lint exceptions](code-comments.md) | What a comment says, and how a lint is excepted | `RUST-4`, `RUST-5`, `RUST-6` |
| [Public API documentation](api-docs.md) | What a doc comment must cover | `PRINCIPLE-8` |
| [Crate re-exports](crate-exports.md) | Where an item is imported from | `PRINCIPLE-9` |
| [Unsafe code](unsafe.md) | When `unsafe` is allowed | `PRINCIPLE-10` |
| [Workspace dependencies](dependencies.md) | Where versions and features are declared | `PRINCIPLE-12` |

## The work around the code

| Document | What it is for | Anchors |
|---|---|---|
| [Testing](testing.md) | What is tested, how, and what is not | `PRINCIPLE-4`, `PRINCIPLE-14`, `TEST-1`, `TEST-2`, `TEST-3` |
| [Acceptance criteria](acceptance-criteria.md) | What a criterion may ask for | `PRINCIPLE-15` |
| [Commits and the changelog](commits.md) | Commit messages and changelog entries | `PRINCIPLE-13` |
| [Documentation](documentation.md) | The kinds of document, and how each is written | `DOC-1` to `DOC-7` |
| [Spec pages](spec-pages.md) | How a page of a spec is laid out | `DOC-8` to `DOC-10` |
| [Generated files](generated-files.md) | Which command regenerates what | `GEN-1` |
| [Workflows and skills](workflows.md) | Which of the two to write, what a shipped file may assume, and how a script is called | `LANE-1` to `LANE-4` |
| [What gets built](shipping.md) | Nothing for this repository alone | `PRINCIPLE-16` |

## What a reviewer accepts

| Document | What it is for | Anchors |
|---|---|---|
| [How findings are graded](grading.md) | Changes that are not defects | `GRADE-1`, `GRADE-2` |
| [Threat model](threat-model.md) | Who is trusted | `TRUST-1`, `TRUST-2`, `TRUST-3` |

## Where they are read from

This project's `guidance.documents` is `docs/{guidance,standards}/*.md`: it covers `docs/guidance/` too, where these documents are at older revisions, so a review pinned to one still finds them.
