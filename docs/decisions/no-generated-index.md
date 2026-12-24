# rdm generates no `INDEX.md`

| | |
|---|---|
| **Decided** | 2026-09-11 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/index-removal.md` |

## Decision

rdm writes no index file into a plan repo, and has no command that does. A snapshot to read is printed by `rdm list --format markdown`. [Layout](../specs/plan-data/layout.md#index-files) says how rdm treats an `INDEX.md` that is already there.

## Why

rdm used to rewrite one index for the repo and one for each project on every change. Nothing in rdm read them: every command and web page worked the same lists out for itself.

The two files were what concurrent sessions fought over most, because every session wrote both. Keeping them consistent took a special class of derived paths, a git merge driver, and code that rebuilt the index inside a commit.

The one reason left to keep them was a reader who has no rdm program. The operator settled that: nobody browses the plan repo without rdm.

## Rejected

- **Generating the files but not tracking them in git.** The scan on every change stays, and so do two files that every session writes.
- **Keeping a command that writes them on request.** It would serve only the reader who does not exist.
- **Deleting the files from existing plan repos automatically.** They are tracked, and someone may link to them. A deletion nobody asked for is a loss of data.
- **Leaving old files without saying anything.** Stale content that looks current is worse than either outcome, so the documentation says that rdm no longer maintains them.

## What would reopen this

None was recorded. The decision rests on nobody reading a plan repo without the rdm program.
