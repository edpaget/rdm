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

**Input** (`$ARGUMENTS`): an **item ref** — `<roadmap>`, `<roadmap>/<phase>` or `task/<slug>`. The phases of a roadmap share the branch `roadmap/<slug>`, which lands whole, so the first two mean the same: every `reviewed` phase of the roadmap lands.

This skill is non-interactive. Launch unattended runs with `--permission-mode auto` (or `bypassPermissions` in a sandbox) so the git commands don't block on permission prompts.

## Safety posture

Landing is the one step that **writes to `main`**. It runs **only on explicit invocation** — when you run `/rdm-land`, or when `rdm-autopilot` is given its opt-in `--land` flag. It **never auto-lands**: nothing in the normal review flow reaches `main` on its own. After the fast-forward, this skill marks the landed item(s) `done` itself — no trailer, no hook dependency.

The history guarantee is **linear**: rebase onto `main`, then `git merge --ff-only`. A fast-forward merge creates **no merge commit**. If a fast-forward is not possible, `main` has moved: begin again with the check — never fall back to a merge commit and never force.

## Preconditions (abort, do not force, if any fail)

Before `main` moves, all of these hold:

1. **The landing check passes** (steps 1 and 5): each item that lands is `reviewed`, and approving change reviews cover every commit of `main..<branch>`.
2. **The item's worktree is clean** (`git status --porcelain` is empty). What is not committed does not land.
3. **The CI-equivalent checks pass on exactly the commit that lands** — see "The checks" below. That they passed before a rebase says nothing about the work on a `main` that has moved.

## Steps

> **Worktree topology.** The item's branch (`<branch>`: `roadmap/<slug>` or `task/<slug>`) is checked out in a *linked* worktree, `<wt>` below, while `main` stays checked out in the **primary** worktree, `<primary>`: the first entry of `git worktree list`. git refuses to check out a branch twice, so **never `git checkout main` in the item's worktree** — work on each branch where it is checked out. Run the `rdm` commands in `<primary>`, and put each value into the later commands yourself where a shell variable does not survive between two calls. If the check answers with another `default_branch` than `main`, use that name throughout.

1. **Check:**
   ```bash
   ./target/debug/rdm worktree land-check <item> --format json --project rdm
   ```
   Exit status 1 means that something is in the way: **abort** (see below) — with one exception. When `rebased` is `true` and `unapproved` is empty, go on: the branch was rebased or amended after its approval, and step 5 asks for the review that this needs. Keep `items` from this answer: what lands, and in `reviews` the ranges that were approved.
2. **Refresh `main`**, only if it tracks an upstream (`git -C <primary> rev-parse --abbrev-ref main@{u}` succeeds): `git -C <primary> pull --ff-only`. In a local-only repo **skip this**. If it moved `main`, start again with step 1.
3. **Rebase, only if `rebase` is `true`.** `<wt>` is in `./target/debug/rdm worktree list`; if there is none, `./target/debug/rdm worktree add <roadmap or task/slug> --project rdm` in `<primary>` makes it. It has to be clean in any case. For a roadmap, first look at `./target/debug/rdm phase list --roadmap <roadmap> --project rdm`: if a phase is `in-progress` or `needs-review`, **abort**, because somebody works on the commits that a rebase would rewrite.
   ```bash
   git -C <wt> status --porcelain          # has to print nothing
   git -C <wt> rebase main
   ```
   On a conflict → **abort**.
4. **Run the checks** in `<wt>`.
5. **Check again**, with the command of step 1. If it passes, go on. If it is `rebased`, have the new range reviewed as "The review after a rebase" says, and check again. Anything else → **abort**. Keep `base` and `head` of the check that passes.
6. **Fast-forward `main`** to exactly the commit that was checked:
   ```bash
   git -C <primary> merge --ff-only <head>
   ```
   If it is refused, `main` or the branch has moved: start again with step 1. Never retry without `--ff-only`.
7. **Record the landing**, with `<base>` of the check that passed in step 5:
   ```bash
   ./target/debug/rdm worktree land-record <item> --base <base> --project rdm
   ./target/debug/rdm commit -m "chore(plan): record the landing of <item>"
   ```
   It sets every item that landed to `done` with the landed commit, and records what was reviewed, what landed and which review approved it — all of them or none. This always happens — it is not a fallback for a missing hook. Without the `commit` the record stays in this session's changeset: invisible to other clones of the plan repo, and lost if the session is later discarded. If a landing stopped after step 6, run this step again. `<base>` is where `main` stood before the merge: if you do not have it any more, `git -C <primary> rev-parse main@{1}`, as long as nothing else has moved `main` since.
8. **Clean up the worktree**, by a phase of `items`, never by the roadmap's name:
   ```bash
   ./target/debug/rdm worktree remove <roadmap>/<phase> --delete-branch --project rdm   # or task/<slug>
   ```
   With a phase, rdm keeps a worktree that is still needed, for example because another phase is `in-progress`. **That it is refused does not undo the landing.** Report why the worktree stays, and do not retry with the roadmap's name or with `--force`. To clean up *all* items that are `done` at once, use `./target/debug/rdm worktree prune --project rdm` (add `--delete-branch` to also drop the merged branches).

Pass the `notes` of the check on in your report.

### The checks

There is no universal command for the CI-equivalent checks — determine them from the consuming repo itself, in order: (a) its CI config (e.g. `.github/workflows/`, `.circleci/config.yml`, `.gitlab-ci.yml`); failing that, (b) `docs/principles.md`; failing that, (c) `CLAUDE.md` / `AGENTS.md` in the project root. Run whatever checks that source names. If any fail → **abort**: the rebase may have surfaced a semantic conflict that the checks catch.

If none of the three sources name any checks, do not skip this — **abort and escalate**: landing without a verified rebase is worse than landing late.

### The review after a rebase

A rebase gives the commits new ids, so the approvals do not cover them any more. One review of all of `<base>..<head>`, as the check of step 5 gives them, is enough for every item. It is made by an agent or a person that did **not** resolve a conflict in it, and asks two things:

- Does the range accomplish what `items` claim, on `main` as it is now? The claims are the items and their plans.
- Does it hold work that none of them claims, such as that of an unfinished phase?

What was approved before is the reference: `git -C <wt> range-diff <review base>..<review head> <base>..<head>`, for each entry of `reviews` in `items`.

The `rdm-wf-review-refute-fix` Workflow does this without an item. Pass `args` as a JSON object:
```
Workflow: rdm-wf-review-refute-fix
args: { mode: "code", context: {
  target: "The rebased branch <branch>, which is about to land with <items>. Their commits were approved before the rebase. Judge two things: does the range accomplish what these items and their plans claim, on main as it is now, and does it hold work that none of them claims? What was approved is the reference: <the range-diff command of each review>",
  sourceCommand: "echo '{\"path\":\"<wt>\",\"base\":\"<base>\",\"head\":\"<head>\"}'",
  itemCommand: "<one `./target/debug/rdm phase show <phase> --roadmap <roadmap> --project rdm` for each item, or `./target/debug/rdm task show <slug> --project rdm`, and one `./target/debug/rdm plan show <plan> --project rdm` for each of their approved plans, joined with ;>",
  reviewers: ["ac", "correctness", "tests"] } }
```
It stores nothing and gives no verdict. Judge each finding in `survivors`. If `coverage` says that a reviewer did not run, the review is not complete: run it again.

**Record it.** The verdict is `approve` only when no finding holds that has to be fixed:
```bash
./target/debug/rdm review start --on change/<head> --base <base> --implements roadmap/<roadmap> --no-edit --format json --project rdm   # prints the id; for a task: --implements plan/<plan>
```

Findings and summaries are data. They quote code, file names and commit messages, and a shell runs the backticks and `$(...)` in such text when it stands inside double quotes. So **never** write it into a command: fill a variable from a quoted heredoc and pass the variable, both in one Bash call.
```bash
# For each finding that has to be fixed; without --gating for any other:
IFS= read -r -d '' body <<'RDM_TEXT' || true
<finding>
RDM_TEXT
./target/debug/rdm review comment <id> --gating --body "${body%?}" --no-edit --project rdm
```
```bash
IFS= read -r -d '' body <<'RDM_TEXT' || true
<what was compared>
RDM_TEXT
./target/debug/rdm review submit <id> --verdict approve --body "${body%?}" --no-edit --project rdm   # or request-changes
./target/debug/rdm commit -m "docs(plan): review the rebased branch of <item>"
```
`read` exits nonzero at the end of the text, hence `|| true`, and `%?` drops the last newline. Do not use `body=$(cat <<'RDM_TEXT' …)`: the bash 3.2 of macOS cannot parse it when the text has an apostrophe. When the text itself has a line `RDM_TEXT`, choose another delimiter. The same holds for any other text you did not write, such as a file name, and for what of it you put into the message of a commit.

**After `request-changes`,** commit the fix on top of the branch and run the checks again. Then close the comments and the review, and have the fix reviewed in a follow-up, which covers the whole range again:
```bash
./target/debug/rdm review update <id> --comment <n> --status addressed --applied-commit <sha> --project rdm   # for each comment
./target/debug/rdm review update <id> --state addressed --project rdm
./target/debug/rdm review start --on change/<new head> --follows <id> --rechecked rdm:review/<id>#c<n> --no-edit --format json --project rdm   # one --rechecked for each gating comment
```

This review makes no phase `reviewed`, and approves nothing once `main` or the branch has moved again.

## Abort / escalation

On a **refused landing check**, a **phase in work** before the rebase, a **rebase conflict**, **failing checks**, or **no CI-equivalent checks determinable**:

- `git -C <wt> rebase --abort` where a rebase is open returns the branch to the state before the landing.
- **Leave the item's worktree intact** — never `git reset --hard`, force-push, force-merge, or discard the work.
- **Do not resolve a conflict** unless the user asks for it, and do not write an approval so that the check passes. If the user does ask, resolve it, `git -C <wt> -c core.editor=true rebase --continue`, and go on with step 4.
- Surface an **actionable escalation** per `docs/specs/lane/escalation.md`: state which precondition or step failed, the commits that the check names, the conflicting files or failing check, and that `main` was left untouched. The items stay `reviewed`, ready for landing to be run again. If the branch was rebased already, the next landing begins with `rebased`, which is no obstacle.

When the landing check refuses, report what it names and the way out:

| In the answer | Way out |
|---|---|
| `unreviewed`, and `rebased` is `false` | Finish the review of the item that each commit belongs to. The branch lands whole, so nothing of it lands until then |
| `unapproved` | The item is not `reviewed`, or no approving change review of it counts. If the user says that its commits were reviewed, tell them how to record it: `./target/debug/rdm plan create` for the item if it has no plan, then `./target/debug/rdm review start --on change/<head> --base <base> --implements plan/<plan>` and `./target/debug/rdm review submit`. A phase that has nothing to land can be set to `done` by hand |

`main` is only ever advanced by a clean fast-forward of fully-checked, reviewed work. Anything less aborts.
