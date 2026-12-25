# Guidance is several documents, selected for each agent

| | |
|---|---|
| **Decided** | 2026-09-27 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/specs-and-standards.md` |

## Decision

A project tells agents how it wants to be built in several documents in its source repository. Each says at which stage, for which paths and for which reviewers it applies, and each agent gets only those that apply to it. [Guidance documents](../specs/review/guidance-documents.md) describes the format, and [guidance selection](../specs/review/guidance-selection.md) the commands.

These choices belong to it:

- **Three kinds.** `architecture` is a rule about the code, `practice` a rule about the work, `premise` a fact to take as given. A finding may cite a broken rule. A premise never proves a finding wrong; it makes it an observation that holds nothing back.
- **One setting for the location,** a glob.
- **Read at the base of a change.** A branch cannot rewrite the rules it is judged by. A change to a rule and to its code together is judged by the old rule.
- **No commands in a document.** What must be enforced is a command in [`dispatch.verify`](../specs/review/verify-gate.md). The document says why.
- **Not also loaded through `CLAUDE.md`,** or every agent would pay for it twice.

## Why

Reviewers used to read one file with a fixed name, or else `CLAUDE.md`. Rules could not be split up, or limited to part of the code or to one stage. Nobody could tell which version of a rule a plan had been judged by. A practice such as writing the test first was read by every agent, and nothing told the planner that it applied to planning.

Standing context raises cost without reliably helping agents, so each should get little and get what fits.

The rules live with the code because they change with it: in the same commit, seen in the same diff, and dropped with an abandoned branch.

## Rejected

- **One file with a fixed name.** It is still read when a project has no guidance documents, so older projects keep working.
- **Guidance as an entity in the plan repo.** It would not change together with the code.

## What would reopen this

None was recorded.
