# A phase is named by its file, and the file is never renamed

| | |
|---|---|
| **Decided** | 2026-12-14 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/phase-identity.md` |

## Decision

A phase is named by its file and ordered by a number in the file. Reordering changes numbers only. Files from older releases keep their names, `phase-<n>-<slug>.md`, for good. [Phase identity](../specs/plan-data/phase-identity.md) describes how a phase is named and found.

## Why

Links, reviews and run records name a phase by its file. When the number was part of the name, moving a phase renamed files, and broke everything that named them. A number that is only a field can change without that.

A link in the old form, `phase-1-design`, still finds `design.md`. The other way round it does not work: `design` does not find `phase-1-design.md`. A roadmap can hold both `phase-1-design.md` and `phase-4-design.md`, and `design` could mean either. In the direction that works there is at most one such file.

**Accepted consequence.** The roadmap is part of a phase's name, so a phase that moves to another roadmap gets a new name, and references to it have to be changed by hand. Moving within a roadmap never has that cost.

## Rejected

- **Renaming the old files once,** with a command or automatically. It would break every link, review and run record that has the old name, and the old names keep working without it.
- **Letting a bare name find an old file.** It is ambiguous, as shown above.

## What would reopen this

None was recorded. The decision rests on other documents naming a phase by its file.
