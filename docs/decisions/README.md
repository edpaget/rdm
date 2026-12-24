# Decisions

Why each binding choice was made. A record here explains a choice and does not describe what rdm does now: it links the document that does.

Each record gives the date, the decision, the reasons, what was rejected and what would reopen it. **Original** is a command that prints the longer document the record was made from, as it was before it was removed. A record is replaced, not extended, when its decision changes.

## Plan data

| Record | Decision |
|---|---|
| [Git for remotes, merges and worktrees](git-command-for-remotes-and-merges.md) | `gix` does local object work. Clone, fetch, push, merge and worktrees run the installed `git` |
| [No generated index](no-generated-index.md) | rdm generates no `INDEX.md` and has no command that does |
| [Commit one session's changes](commit-one-sessions-changes.md) | `rdm commit`, `rdm status` and `rdm discard` cover only what the caller's own session wrote |
| [Prefer splitting a session](prefer-splitting-a-session.md) | When session identity is uncertain, one session's work is split and two sessions are never merged |
| [The server stages by default](server-stages-by-default.md) | `rdm serve` stages writes, says so on every one, and commits only with `--autocommit` |
| [Refuse stale writes by content](refuse-stale-writes-by-content.md) | A write or commit over content another session changed is refused, by comparing the content |

## Review and the autonomous lane

| Record | Decision |
|---|---|
| [Workflows hold only judging agents](workflows-hold-only-judging-agents.md) | A workflow script dispatches only agents that judge. The caller reads and writes, and passes names, never documents |
| [Codex judgments run through `codex exec`](codex-judgments-run-through-codex-exec.md) | Each Codex judgment is a fresh `codex exec`, and its parent process does all writes |
| [`reviewed` is gated by rdm](reviewed-is-gated-by-rdm.md) | rdm itself refuses `reviewed` without an approved plan and a matching change review |
| [Plan reviewers stay separate](plan-reviewers-stay-separate.md) | Each subject of a review has its own finder. The ones that always run are not merged |
| [Refuter calls are shared](refuter-calls-are-shared.md) | One refuter checks several findings and gives each its own verdict |
| [Refuters stay on the strongest model](refuters-stay-on-the-strongest-model.md) | Refuters are not moved to a cheaper model |
| [Refuter precision by replay](refuter-precision-by-replay.md) | Refuter quality is measured by replaying recorded findings, whose data is never committed and whose reports change no default |
| [Token cost basis](token-cost-basis.md) | Token cost is counted from transcripts, once for each request, in four classes |

## Testing and tooling

| Record | Decision |
|---|---|
| [Workflow JavaScript is tested under Node](workflow-javascript-is-tested-under-node.md) | Rust tests run the shipped JavaScript in a Node process, and Rust owns the scenarios and assertions |

## Documents

| Record | Decision |
|---|---|
| [No formal spec system](no-formal-spec-system.md) | rdm has no spec entity, requirement numbers or landing gate. Specs are plain markdown that code cites |
| [Guidance is selected per agent](guidance-is-selected-per-agent.md) | Guidance is several documents, selected by stage, path and reviewer, and read at the base of a change |
| [Standing deviations become proposed tasks](standing-deviations-become-proposed-tasks.md) | Old breaches of a standard are proposed as tasks. They never gate, and are never fixed automatically |

## Deleted without a record

Two older documents held no choice that still binds. These commands print them:

| Document | What it was |
|---|---|
| `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/gix-reftable-status.md` | A status note on git's reftable format in `gix`, which advised doing nothing |
| `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/review-evidence-closeout.md` | A reconciliation of the review records of one finished piece of work |
