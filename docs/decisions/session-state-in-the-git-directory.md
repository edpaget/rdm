# Session state is kept inside the git directory

| | |
|---|---|
| **Decided** | 2026-08-07 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/session-identity.md` |

## Decision

What rdm records about sessions is stored in the git directory of the plan repo, and nowhere else in the plan repo. [Changesets](../specs/plan-data/changesets.md#where) says where exactly.

## Why

A commit of the whole tree takes in every file of the plan repo, and so does the list of changed files. Neither reads `.gitignore`. The git directory is the one place that both leave out, so the state cannot get into a commit, and never shows up as somebody's work.

It also gives each worktree its own state, because each has its own git directory. That is right: two worktrees have different files.

**Accepted consequence.** Whoever changes how a commit or the status collects files has to go on leaving out the git directory. Otherwise session state gets into commits.

## Rejected

- **A directory in the plan repo, listed in `.gitignore`.** rdm does not read that file when it commits, so the state would be committed.

Without git there is no such place. The state is then kept in the user's state directory, outside the plan repo.

## What would reopen this

None was recorded. The decision rests on neither commits nor `rdm status` reading `.gitignore`.
