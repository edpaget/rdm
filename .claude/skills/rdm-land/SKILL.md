---
name: rdm-land
description: Land a reviewed rdm item to `main` with linear history (rebase + merge --ff-only), re-running CI-equivalent checks first, then clean up its worktree — aborting and escalating on conflict or failure instead of force-merging
allowed-tools:
  - Read
  - Bash
  - Glob
  - Grep
  - Agent
  - Workflow
---

Land **one** `reviewed` rdm item onto `main` with **linear history** and then clean up after it. This is the landing tail of autonomous execution: `rdm-dispatch-phase` / `rdm-autopilot` drive an item to `reviewed` on its `roadmap/<slug>` (or `task/<slug>`) branch but deliberately **never touch `main`**. This skill performs that final, consequential integration — rebasing the branch onto `main` and fast-forwarding — and then marks the landed item(s) `done` itself, directly.

**IMPORTANT: This is the rdm source repo. Always run `cargo build` first, then use `./target/debug/rdm` — never bare `rdm`. If you modify any rdm source, `cargo build` again before running it.**

## Contract

**Input** (`$ARGUMENTS`): an **item ref** — `<roadmap>/<phase>`, `task/<slug>`, or a bare `<roadmap>` (lands all its `reviewed` phases). This names the single item to land.

This skill is non-interactive. Launch unattended runs with `--permission-mode auto` (or `bypassPermissions` in a sandbox) so the git commands don't block on permission prompts.

## Safety posture

Landing is the one step that **writes to `main`**. It runs **only on explicit invocation** — when you run `/rdm-land`, or when `rdm-autopilot` is given its opt-in `--land` flag. It **never auto-lands**: nothing in the normal review flow reaches `main` on its own. After the fast-forward, this skill marks the landed item(s) `done` itself — no trailer, no hook dependency.

The history guarantee is **linear**: rebase onto `main`, then `git merge --ff-only`. A fast-forward merge creates **no merge commit**. If a fast-forward is not possible, that is a signal to abort — never fall back to a merge commit and never force.

## Preconditions (abort, do not force, if any fail)

Before `main` moves, confirm all of:

1. **The item is `reviewed`.** For a task, read it: `./target/debug/rdm task show <slug> --project rdm`. For a roadmap or a phase the landing check of step 3 says so. Anything else — `needs-review`, `blocked`, already `done` — stops the landing: only reviewed work lands.
2. **The landing check passes** (step 3), for a roadmap or a phase: approving change reviews cover every commit that would land.
3. **The item's worktree is clean** (`git status --porcelain` is empty). This is for case A of step 4 only; case B does not touch that worktree.
4. **The CI-equivalent checks pass after the rebase** — see "The checks" below. That they passed before says nothing about the work on a `main` that has moved.

## Steps

> **Worktree topology.** rdm uses **one worktree per roadmap**: the item's branch (`roadmap/<slug>` or `task/<slug>`) is checked out in a *linked* worktree, `<wt>` below, while `main` stays checked out in the **primary** worktree, `<primary>`: the first entry of `git worktree list`. git refuses to check out a branch twice, so **never `git checkout main` in the item's worktree** — work on each branch where it is checked out. Run the `rdm` commands in `<primary>`, and put each value into the later commands yourself where a shell variable does not survive between two calls.

1. **Find out what lands.** `<roadmap>/<phase>` lands that phase, and a bare `<roadmap>` every phase of it that is `reviewed`. The phases share the branch `roadmap/<slug>`, which can hold unreviewed work too, so only the part that the check names lands. A `task/<slug>` has a branch of its own and lands whole: read that it is `reviewed`, skip step 3, and take case A. The same goes for a phase whose commits are on a branch of its own, `phase/<roadmap>/<phase>`.
2. **Refresh `main`**, only if it tracks an upstream (`git -C <primary> rev-parse --abbrev-ref main@{u}` succeeds): `git -C <primary> pull --ff-only`. In a local-only repo **skip this** — `git pull` would fail with "no tracking information". It comes before the check, which compares with `main`.
3. **Run the landing check:**
   ```bash
   ./target/debug/rdm worktree land-check <roadmap>/<phase> --format json --project rdm   # or <roadmap>
   ```
   If it exits with 1, **abort**: nothing lands (see below). Otherwise keep from its answer:
   - `commit`: the commit to land up to, or `null` when nothing has to land;
   - `tip`: `true` when no commit follows that still has to land;
   - `phases`: every phase that is `done` after this landing. Take these, not each phase that is `reviewed`;
   - `notes`: pass them on in your report.
4. **Rebase, check, and fast-forward `main`.**

   **Case A — a task, or `tip` is `true`**, also when `commit` is `null`. Work in the item's own worktree (`./target/debug/rdm worktree list`). If a roadmap has none, `./target/debug/rdm worktree add <roadmap> --project rdm` in `<primary>` makes it.
   ```bash
   git -C <wt> status --porcelain          # has to print nothing
   git -C <wt> rebase main
   # the checks, in <wt>
   landed=$(git -C <wt> rev-parse HEAD)
   git -C <primary> merge --ff-only "$landed"
   ```
   Always run the merge. With `commit` `null` the rebase drops the commits that `main` has already, and the merge then does nothing, unless the branch ends in an empty commit: that one moves `main`, or the branch would stay ahead of it and not be removed. When `HEAD` is the same commit as `main` after the rebase, there is nothing to check.

   **Case B — `tip` is `false` and there is a `commit`.** Other commits follow, so the shared worktree and its branch stay as they are, and the landing runs in a throwaway worktree. `<id>` is `land-` and the first 12 characters of `commit`.
   ```bash
   land=$(./target/debug/rdm worktree throwaway <id> --head <commit> --source <primary>)
   git -C "$land" rebase main
   # the checks, in $land
   landed=$(git -C "$land" rev-parse HEAD)
   git -C <primary> merge --ff-only "$landed"
   ./target/debug/rdm worktree throwaway-remove <id> --source <primary>
   ```
   That worktree has none of the ignored files of the other one, such as installed dependencies. Set it up as the project sets up a fresh checkout before the checks.

   **Neither — `tip` is `false` and `commit` is `null`.** The phase has nothing left to land, and other work stays on the branch. Run no rebase and no merge; `landed` is `git -C <primary> rev-parse main`.

   On a conflict or a failing check → **abort** (see below). The merge has to be a true fast-forward, with **no merge commit**. If `--ff-only` is refused, abort — do **not** retry without it.
5. **Mark what landed `done`, directly**, each phase of `phases`, or the task:
   ```bash
   ./target/debug/rdm phase update <phase> --status done --commit <landed> --no-edit --roadmap <slug> --project rdm
   # or, for a task:
   ./target/debug/rdm task update <slug> --status done --commit <landed> --no-edit --project rdm
   ```
   Every phase records the landed commit, not a last commit of its own: which one that was cannot always be told, and the landed one is always on `main` and contains the phase. This write always happens — it is not a fallback for a missing hook.

   **Commit this batch.** Each update only stages its change to disk. Once all are written, run `./target/debug/rdm commit -m "chore(plan): mark <item(s)> done after landing"` once. Without it the record stays in this session's changeset: invisible to other clones of the plan repo, and lost if the session is later discarded.
6. **Clean up the worktree:**
   ```bash
   ./target/debug/rdm worktree remove <roadmap>/<phase> --delete-branch --project rdm   # or task/<slug>
   ```
   After a bare `<roadmap>` too, name one of the phases just set to `done`, never the roadmap: with a phase, rdm keeps a worktree that is still needed. **That it says so is a normal end of a landing.** It means that commits stay on the branch, or that another phase is in work. Report it, and do not retry with the roadmap's name or with `--force`. If the output names another branch than the one that landed, a leftover worktree of the single phase was removed: run the command once more. To clean up *all* items that are `done` at once, use `./target/debug/rdm worktree prune --project rdm` (add `--delete-branch` to also drop the merged branches).

### The checks

There is no universal command for the CI-equivalent checks — determine them from the consuming repo itself, in order: (a) its CI config (e.g. `.github/workflows/`, `.circleci/config.yml`, `.gitlab-ci.yml`); failing that, (b) `docs/principles.md`; failing that, (c) `CLAUDE.md` / `AGENTS.md` in the project root. Run whatever checks that source names. They run on exactly the commits that land. If any fail → **abort**: the rebase may have surfaced a semantic conflict that the checks catch.

If none of the three sources name any checks, do not skip this — **abort and escalate**: landing without a verified rebase is worse than landing late.

## Abort / escalation

On a **refused landing check**, a **rebase conflict**, **failing checks**, or **no CI-equivalent checks determinable**:

- `git rebase --abort` in the worktree where a rebase is open returns its branch to the state before the landing. In case B, then remove the throwaway worktree: `./target/debug/rdm worktree throwaway-remove <id> --source <primary>`.
- **Leave the item's worktree intact** — never `git reset --hard`, force-push, force-merge, or discard the work.
- **Do not resolve a conflict**, and do not write an approval so that the check passes. Both are for someone to decide.
- Surface an **actionable escalation** per `docs/specs/lane/escalation.md`: state which precondition or step failed, the conflicting files or failing check, and that `main` was left untouched. The item stays `reviewed`, ready for landing to be run again.

When the landing check refuses, report each commit it names and the way out:

| In the answer | Way out |
|---|---|
| `unreviewed` | Finish the review of the phase the commit belongs to, or land the phases before it alone |
| `missing` | An approved commit is gone. The phase needs a new change review as it is now |
| `changed` | A rebase or an amend changed approved commits. One review of the roadmap vouches for them: see "After a conflict", from the review on |
| `unapproved` | The phase is not `reviewed`, or no approving change review of it counts. If the user says that the commits were reviewed, tell them how to record it: `./target/debug/rdm plan create` for the phase if it has no plan, then `./target/debug/rdm review start --on change/<head> --base <base> --implements plan/<plan>` and `./target/debug/rdm review submit` |

## After a conflict

**Only when the user asks for the conflict to be resolved.** This is not part of a landing. It is done once for all phases of the roadmap, on the shared branch, and one review of the roadmap is enough for them. A `task/<slug>` whose approved commits change needs a review of the task instead.

**Before it,** the landing check passes, `<wt>` is clean, and `./target/debug/rdm phase list --roadmap <roadmap> --project rdm` shows no phase `in-progress` or `needs-review`. Otherwise stop and say what is missing.

1. **Rebase the shared branch.** Keep each approved commit as one commit, with its author, date and subject: no squash, no split, no reword.
   ```bash
   git -C <wt> rebase main
   # at each stop: resolve, `git -C <wt> add <files>`, then
   git -C <wt> -c core.editor=true rebase --continue
   ```
   If `main` already has all that a commit did, keep it as an empty one before `--continue`: `git -C <wt> commit --allow-empty -C REBASE_HEAD`.
2. **Run the checks** in `<wt>`.
3. **Run the landing check again.** If it passes, no approved content changed, and no review is needed. Otherwise it exits with 1, with `changed` and `review`. If it names anything `unreviewed` or `missing`, stop and report that first: this review does not help there.
4. **Have the range `review.base`..`review.head` reviewed** by an agent or a person that did **not** resolve the conflict. For each pair of `changed`, `git -C <wt> range-diff --creation-factor=999 <old>^! <new>^!` shows what the resolution changed. The questions are: did the resolution keep what was approved, and do the changed parts work with what is new on `main`?

   The `rdm-wf-review-refute-fix` Workflow does this without an item. Pass `args` as a JSON object:
   ```
   Workflow: rdm-wf-review-refute-fix
   args: { mode: "code", context: {
     target: "The rebased commits of roadmap <roadmap>. They were approved before, and a conflict changed some. Judge two things only: did the resolution keep what was approved, and do the changed parts work with what is new on main? Compare each pair with: <the range-diff command of each pair>",
     sourceCommand: "echo '{\"path\":\"<wt>\",\"base\":\"<review.base>\",\"head\":\"<review.head>\"}'",
     itemCommand: "./target/debug/rdm roadmap show <roadmap> --project rdm",
     reviewers: ["correctness", "tests"] } }
   ```
   It stores nothing and gives no verdict. Judge each finding in `survivors`. If `coverage` says that a reviewer did not run, the review is not complete: run it again.
5. **Record the review**, in `<wt>`. The verdict is `approve` only when no finding holds that has to be fixed:
   ```bash
   ./target/debug/rdm review start --on change/<review.head> --base <review.base> --implements roadmap/<roadmap> --no-edit --format json --project rdm   # prints the id
   ./target/debug/rdm review comment <id> --body "<finding>" --no-edit --project rdm    # for each finding that holds
   ./target/debug/rdm review submit <id> --verdict approve --body "<what was compared>" --no-edit --project rdm   # or request-changes
   ./target/debug/rdm commit -m "docs(plan): review the rebased commits of <roadmap>"
   ```
6. **After `request-changes`,** put the fix into the commit it corrects, then go back to 2. The ids are new, so a full review follows, not a follow-up:
   ```bash
   git -C <wt> add <files>
   git -C <wt> commit --fixup=<sha>
   GIT_SEQUENCE_EDITOR=true git -C <wt> rebase -i --autosquash main
   ```
7. After an approval, landing starts again with step 1 above.

The review vouches only for commits that stand for an approved one. It gets no unreviewed commit in, and makes no phase `reviewed`.

`main` is only ever advanced by a clean fast-forward of fully-checked, reviewed work. Anything less aborts.
