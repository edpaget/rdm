---
name: rdm-land
description: Land explicitly authorized, independently reviewed rdm work with checked linear history and verified completion tracking.
---

# Explicit landing

Discovery of this skill is not permission to merge. Require an explicit user request to land the named item/branch. Use the configured `RDM_BIN` (rebuilt development binary in rdm's own repo) or installed `rdm`, carrying the same `RDM_ROOT`, `RDM_PROJECT`, and stable `RDM_SESSION` into each shell call. Do not change permission settings or bypass sandbox approvals.

```bash
"${RDM_BIN:-rdm}" phase show <phase> --roadmap <roadmap> --format json --project rdm
"${RDM_BIN:-rdm}" worktree list --project rdm
```

Use `task show <slug>` for tasks. Require `reviewed` plus independent review evidence covering the actual branch diff. If evidence, scope, or branch identity is unclear, stop and ask. Never mark unreviewed work done, and never write an approval so that a check passes.

Resolve the configured default branch and its existing worktree, `<default-worktree>`, with git. Never check out the default branch inside the implementation worktree, `<worktree>`. If the default branch has an upstream, refresh it with `pull --ff-only` in its own worktree; otherwise skip network refresh.

## How much lands

A task has a branch of its own, which lands whole. The phases of a roadmap share a branch, so landing one must not sweep in unreviewed work. Ask rdm how far the branch can land:

```bash
"${RDM_BIN:-rdm}" worktree land-check <roadmap>/<phase> --format json --project rdm   # or <roadmap>, for all its reviewed phases
```

Exit status 1 means that nothing lands: report the commits it names. `unreviewed` ones need the review of their phase, `missing` ones a new change review of the phase, and `changed` ones a review of the roadmap (see "After a conflict"). `unapproved` phases are not `reviewed`, or have no approving change review that counts. Otherwise `commit` is the commit to land up to, `phases` are the phases to mark done, and `tip` says which case applies. Pass its `notes` on.

**Case A: a task, or `tip` is true**, also when `commit` is null. Use the item's worktree, which must be clean. If a roadmap has none, `worktree add <roadmap>` makes it.

```bash
git -C <worktree> rebase <default-branch>
# the checks, in <worktree>
landed=$(git -C <worktree> rev-parse HEAD)
git -C <default-worktree> merge --ff-only "$landed"
```

Always run the merge: it does nothing when the branch equals the default branch, and otherwise the branch would stay ahead of it.

**Case B: `tip` is false and `commit` is set.** Other commits follow, so leave the shared worktree and its branch alone and land from a throwaway worktree. `<id>` is `land-` and the first 12 characters of `commit`. The worktree has no ignored files, so set it up like a fresh checkout before the checks.

```bash
land=$("${RDM_BIN:-rdm}" worktree throwaway <id> --head <commit> --source <default-worktree>)
git -C "$land" rebase <default-branch>
# the checks, in $land
landed=$(git -C "$land" rev-parse HEAD)
git -C <default-worktree> merge --ff-only "$landed"
"${RDM_BIN:-rdm}" worktree throwaway-remove <id> --source <default-worktree>
```

**Neither: `tip` is false and `commit` is null.** Nothing has to land. The landed commit is the tip of the default branch.

The checks are the repository's CI-equivalent checks, discovered from CI configuration, principles, or project instructions. If none are defined, stop for direction. If conflicts occur, abort the active rebase, remove the throwaway worktree if there is one, and report them: landing resolves none. If checks fail after a completed rebase, retain the item's worktree and report the failure; do not reset away work. A refused fast-forward is not permission for a merge commit or force operation.

## Recording it

Verify the landed SHA is on the default branch, then mark each of `phases`, or the task, done with it:

```bash
"${RDM_BIN:-rdm}" phase update <phase> --roadmap <roadmap> --status done --commit <landed-sha> --no-edit --project rdm
# For a task: task update <slug> --status done --commit <landed-sha> --no-edit
"${RDM_BIN:-rdm}" status
"${RDM_BIN:-rdm}" commit -m "chore(plan): record verified landing"
```

Report the landing and completion state. Remove the worktree and branch only when cleanup is authorized:

```bash
"${RDM_BIN:-rdm}" worktree remove <roadmap>/<phase> --delete-branch --project rdm   # or task/<slug>
```

Name a phase that was just marked done, never the roadmap: rdm then keeps a shared worktree that has unlanded commits or another phase in work. That refusal is a normal end. Do not retry with the roadmap's name or with `--force`. If the output names another branch than the one that landed, a leftover worktree of the single phase was removed: run it once more. Never broadly prune other worktrees. No force-push, destructive reset, automatic next-item dispatch, or implicit landing is part of this skill.

## After a conflict

Only when the user asks for the conflict to be resolved. It is done once for all phases of a roadmap. A task whose approved commits change needs a review of the task instead.

The landing check passes before it, `<worktree>` is clean, and no phase of the roadmap is `in-progress` or `needs-review`. Rebase the shared branch, and keep each approved commit as one commit with its author, date and subject:

```bash
git -C <worktree> rebase <default-branch>
# at each stop: resolve, `git add`, then
git -C <worktree> -c core.editor=true rebase --continue
# if the default branch already has all that a commit did, before --continue:
git -C <worktree> commit --allow-empty -C REBASE_HEAD
```

Run the checks, then `worktree land-check` again. If it passes, no review is needed. Otherwise its `review` has the `base` and `head` to review, and `changed` each pair to compare with `git range-diff --creation-factor=999 <old>^! <new>^!`. Stop here and report both: an independent reviewer who did not resolve the conflict judges whether the resolution kept what was approved, and whether the changed parts work with what is new on the default branch. Record that reviewer's verdict in `<worktree>`:

```bash
"${RDM_BIN:-rdm}" review start --on change/<head> --base <base> --implements roadmap/<roadmap> --no-edit --format json --project rdm
"${RDM_BIN:-rdm}" review comment <id> --body "<finding>" --no-edit --project rdm
"${RDM_BIN:-rdm}" review submit <id> --verdict <approve|request-changes> --body "<what was compared>" --no-edit --project rdm
"${RDM_BIN:-rdm}" commit -m "docs(plan): review the rebased commits of <roadmap>"
```

After `request-changes`, put the fix into the commit it corrects and have the whole range reviewed again:

```bash
git -C <worktree> commit --fixup=<sha>
GIT_SEQUENCE_EDITOR=true git -C <worktree> rebase -i --autosquash <default-branch>
```

After an approval, landing starts again from the beginning.
