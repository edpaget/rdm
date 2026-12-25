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
| [Session state in the git directory](session-state-in-the-git-directory.md) | What rdm records about sessions is kept where a commit of the whole tree cannot take it in |
| [Changeset journals are appended to](changeset-journals-are-appended-to.md) | A commit adds to a session's journal. Only a clean-up rewrites it, under a lock |
| [Phase files are never renamed](phase-files-are-never-renamed.md) | A phase is named by its file and ordered by a number in it. Old files keep their names |
| [Commit links are source links](commit-links-are-source-links.md) | A commit is linked as `rdm:src@<sha>`, and has no link name of its own |
| [Annotations of any revision](annotations-of-any-revision.md) | A path without a revision finds annotations of every revision, and lines are never translated |

## Review and the autonomous lane

| Record | Decision |
|---|---|
| [Workflows hold only judging agents](workflows-hold-only-judging-agents.md) | A workflow script dispatches only agents that judge. The caller reads and writes, and passes names, never documents |
| [Codex judgments run through `codex exec`](codex-judgments-run-through-codex-exec.md) | Each Codex judgment is a fresh `codex exec`, and its parent process does all writes |
| [`reviewed` is gated by rdm](reviewed-is-gated-by-rdm.md) | rdm itself refuses `reviewed` without an approved plan and a matching change review |
| [No status `planned`](no-planned-status.md) | rdm has no status `planned`. Whether an item has an approved plan is read from the plan |
| [Unreviewed documents are not marked](unreviewed-documents-are-not-marked.md) | Nothing on an item says that its document awaits a review. Whether it had one is read from its reviews |
| [Reviews store bare commits](reviews-store-bare-commits.md) | A review stores commit ids. Links are made from them when it is read |
| [Change reviews read the configured source](change-reviews-read-the-configured-source.md) | A change review falls back to the configured repository. `link check` reads only the checkout it runs in |
| [Follow-ups approve through their chain](follow-ups-approve-through-their-chain.md) | An approving follow-up counts only with the reviews it builds on, back to a full one |
| [The gate is off by default](the-reviewed-gate-is-off-by-default.md) | `reviewed` is not checked until a plan repo or a project turns the gate on |
| [The override is for people](the-override-is-for-people.md) | No orchestrating skill passes over the gate. A person can, with a reason |
| [The override never covers a dirty worktree](the-override-never-covers-a-dirty-worktree.md) | The override passes over missing records, never over uncommitted work |
| [One verify command](one-verify-command.md) | A project has one verify command, which rdm runs whole |
| [Guessed verify commands are not configured](guessed-verify-commands-are-not-configured.md) | A command that an agent worked out goes into the item's plan, never into the configuration |
| [Work lands by fast-forward](land-by-fast-forward.md) | Work lands by rebase and fast-forward. Where that is not possible the landing stops |
| [Landing is asked for](landing-is-asked-for.md) | Reviewed work stays on its branch until someone asks for it to be landed |
| [Landed phases share the landed commit](landed-phases-share-the-landed-commit.md) | Every phase that lands with a roadmap's branch records the landed tip |
| [Plan reviewers stay separate](plan-reviewers-stay-separate.md) | Each subject of a review has its own finder. The ones that always run are not merged |
| [Refuter calls are shared](refuter-calls-are-shared.md) | One refuter checks several findings and gives each its own verdict |
| [Refuters stay on the strongest model](refuters-stay-on-the-strongest-model.md) | Refuters are not moved to a cheaper model |
| [Refuter precision by replay](refuter-precision-by-replay.md) | Refuter quality is measured by replaying recorded findings, whose data is never committed and whose reports change no default |
| [Token cost basis](token-cost-basis.md) | Token cost is counted from transcripts, once for each request, in four classes |

## Testing and tooling

| Record | Decision |
|---|---|
| [Workflow JavaScript is tested under Node](workflow-javascript-is-tested-under-node.md) | Rust tests run the shipped JavaScript in a Node process, and Rust owns the scenarios and assertions |
| [Slow checks stay out of the commit hook](slow-checks-stay-out-of-the-commit-hook.md) | This repository's commit hook runs only quick checks. The slow ones run once for each phase, and at landing |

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
