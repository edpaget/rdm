# A path without a revision finds annotations of every revision

| | |
|---|---|
| **Decided** | 2026-09-26 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/link-grammar.md` |

## Decision

Asked what annotates a source file, rdm answers with the annotations of every revision, unless one revision is named. Each says its own revision and lines. Line numbers are compared as they were written, and never translated from one revision to another. [Code annotations](../specs/plan-data/code-annotations.md) describes the lookup.

## Why

Annotations are tied to many commits: a review to the head it judged, a link to its own revision or to that of its phase or task. An answer for `HEAD` alone would leave out everything that was written earlier, even where the file is the same to the byte, and nobody would notice. An answer that shows the revision of each entry leaves the reader to judge what is out of date.

This differs from a link without a revision, which stands for one default. A link names one place to go. The lookup asks what there is anywhere.

A lookup for a commit needs the source repository, although it could often answer without. Which comments belong to the commit depends on the files that exist there, so without the repository the answer would change from machine to machine.

**Accepted consequence.** Without a revision, a lookup for lines is approximate for entries of other revisions. With one it is exact.

## Rejected

- **Taking `HEAD` when no revision is named.** The answer is incomplete without saying so.
- **Taking the commit of the phase or task.** A lookup by path has no phase or task.
- **Translating line numbers with a diff.** It is a mechanism of its own, and it would infer annotations from a change, which rdm never does: a comment on a change says nothing about a file that it does not name.

## What would reopen this

None was recorded.
