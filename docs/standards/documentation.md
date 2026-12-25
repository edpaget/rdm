---
title: Documentation
kind: practice
stages: [plan, implement, review]
scope: ["docs/", "README.md"]
---

These rules bind new and changed documents. Four [guides](../guides/README.md#working-on-rdm) and `docs/estimator-history-eval.md` do not meet them yet.

### DOC-1 — Each document is one of four kinds

The directory says which kind a document is, and the document holds that kind of content only.

| Kind | Directory | Holds | Does not hold |
|---|---|---|---|
| Standard | `docs/standards/` | How rdm is built: the rules, practices and premises its contributors follow | What rdm does |
| Spec | `docs/specs/<area>/` | What rdm does now, one page per capability | Why it does so, or how it came to |
| Decision | `docs/decisions/` | Why one binding choice was made: the question, the choice, the reasons and what it rules out | A description of current behavior |
| Guide | `docs/guides/` | How to do one task, step by step, for a user or a contributor | The full contract, which it links |

Every standard is also a [guidance document](../specs/review/guidance-documents.md): it has frontmatter, and each rule has an anchor.

#### Why

A reader looks for a rule, a behavior, a reason or a procedure, seldom two at once. A page that mixes them makes the reader go through all of it, and goes stale at the speed of its fastest-changing part.

### DOC-2 — A document has at most 1,000 words

Frontmatter, tables and fenced blocks do not count. A longer document is split by subject, and the parts link each other.

#### Why

An agent pays for every word it loads. Short pages let it load only what its task needs.

### DOC-3 — Each directory has an index

The `README.md` of a directory links every document in it, with one line on what each is for. [`docs/README.md`](../README.md) links the index of each directory. A document that is added, moved or removed changes its index in the same commit.

#### Why

A reader who starts at `docs/README.md` can reach every document by following links, without listing files or searching.

### DOC-4 — Link to a heading, do not repeat its text

Each fact is stated in one document. Others link the heading that states it, as `[text](file.md#heading)`, and say no more than their own reader needs to decide whether to follow the link.

#### Why

Two copies of a fact come to disagree, and the reader cannot tell which one is right.

### DOC-5 — Diagrams are Mermaid, where drawing is clearer

A flow, a state machine or a layering is drawn when the drawing is clearer than prose or a table. It is a fenced `mermaid` block. The text around it says what it shows, and does not repeat each arrow.

#### Why

Mermaid is text: it can be reviewed in a diff, GitHub renders it, and an agent can read it.

### DOC-6 — Plain prose in the present tense

- **Say what is true now.** What used to be true belongs in git, in `CHANGELOG.md` or in a decision record. A document names no roadmap, phase or review.
- **Use short sentences and common words.** Give a term of rdm's own a meaning or a link where it first appears.
- **State the rule or the fact first,** then its exceptions, then its reason.
- **Leave out what the reader does not need,** such as praise, announcements of what comes next, and summaries of what was just said.

#### Why

Readers act on these documents. A sentence about the past reads as a fact about the present, and every spare word hides one that matters.

### DOC-7 — A spec reads as an abstract interface

A spec says what goes in, what comes out, what always holds and how it fails. The implementation could be replaced without changing the spec.

| A spec names | A spec does not name |
|---|---|
| Commands, flags and exit codes | Source files |
| Configuration keys and environment variables | Functions, methods and modules |
| The files of a plan repo and their fields | Types and their fields |
| Messages and error codes a caller sees | Tests |
| Crates, as components of the architecture | The change that introduced a behavior |

Code cites the section it implements, as [`RUST-6`](code-comments.md#rust-6--code-cites-the-spec-section-it-implements) says. The spec never points back at the code. [Spec pages](spec-pages.md) says how a page is laid out.

#### Why

A spec that names code is wrong after the next refactoring, though nothing a caller relies on has changed. One written as an interface changes only when the behavior does.
