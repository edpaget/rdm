---
name: rdm-land
description: Land explicitly authorized, independently reviewed rdm work with checked linear history and verified completion tracking.
---

# Explicit landing

Discovery of this skill is not permission to merge. Require an explicit user request to land the named item/branch. Use the configured `RDM_BIN` (rebuilt development binary in rdm's own repo) or installed `rdm`, carrying the same `RDM_ROOT`, `RDM_PROJECT`, and stable `RDM_SESSION` into each shell call. Do not change permission settings or bypass sandbox approvals.

Resolve the default branch's existing worktree, `<default-worktree>`, and the item's, `<worktree>`, with git. Never check out the default branch inside the item's worktree. Never mark unreviewed work done, and never write an approval so that a check passes.

## The sequence

The phases of a roadmap share a branch, and a branch lands whole or not at all. So a roadmap and one of its phases mean the same: every `reviewed` phase lands. A task lands the same way.

1. **Check.**
   ```bash
   "${RDM_BIN:-rdm}" worktree land-check <roadmap|roadmap/phase|task/slug> --format json --project rdm
   ```
   Exit status 1 means that something is in the way: stop, and report what it names. `unreviewed` commits need the review of their item, and `unapproved` items are not `reviewed` or have no approving change review that counts. The one exception is `rebased` with an empty `unapproved`: go on, and step 5 asks for the review. Keep `items`, and take the names `<branch>` and `<default-branch>` from `branch` and `default_branch`. Pass its `notes` on.
2. **Refresh the default branch** with `pull --ff-only` in its own worktree, if it has an upstream. If that moved it, start again with 1.
3. **Rebase, only if `rebase` is true.** `<worktree>` has to be clean in any case; `worktree add <roadmap>` makes one that is missing. Stop if another phase of the roadmap is `in-progress` or `needs-review`, because a rebase would rewrite the commits that somebody works on.
   ```bash
   git -C <worktree> rebase <default-branch>
   ```
   On a conflict, run `rebase --abort` and report it. Resolve one only when the user asks for it; then go on with 4.
4. **Run the checks** in `<worktree>`: the repository's CI-equivalent ones, discovered from CI configuration, principles, or project instructions. If none are defined, stop for direction. If one fails, keep the worktree and report the failure; do not reset away work.
5. **Check again** with the command of 1. If it is `rebased`, have the range reviewed as below, and check again. Keep `base` and `head` of the check that passes.
6. **Fast-forward.**
   ```bash
   git -C <default-worktree> merge --ff-only <head>
   ```
   If it is refused, start again with 1. That is no permission for a merge commit or force operation.
7. **Record it.**
   ```bash
   "${RDM_BIN:-rdm}" worktree land-record <item> --base <base> --project rdm
   "${RDM_BIN:-rdm}" commit -m "chore(plan): record verified landing"
   ```
   It sets every item that landed to `done`, with what was reviewed, what landed and which review approved it. If a landing stopped after 6, run this step again.
8. **Clean up**, only when that is authorized:
   ```bash
   "${RDM_BIN:-rdm}" worktree remove <roadmap>/<phase> --delete-branch --project rdm   # or task/<slug>
   ```
   Name a phase of `items`, never the roadmap: rdm then keeps a shared worktree where another phase is in work. That it is refused does not undo the landing. Report it, and do not retry with the roadmap's name or with `--force`. Never broadly prune other worktrees.

Report the landing and completion state. No force-push, destructive reset, automatic next-item dispatch, or implicit landing is part of this skill.

## The review after a rebase

A rebase gives the commits new ids, so the approvals do not cover them any more. Stop here and have an independent reviewer who did not resolve a conflict in it judge all of `<base>..<head>`. Give the reviewer the items and their plans, and for each range in their `reviews`:

```bash
git -C <worktree> range-diff <review base>..<review head> <base>..<head>
```

The reviewer answers two questions. Does the range accomplish what the items claim, on the default branch as it is now? Does it hold work that none of them claims, such as that of an unfinished phase? Record that reviewer's verdict:

```bash
"${RDM_BIN:-rdm}" review start --on change/<head> --base <base> --implements roadmap/<roadmap> --no-edit --format json --project rdm   # for a task: --implements plan/<plan>
```

Findings and summaries quote code, file names and commit messages, and a shell runs the backticks and `$(...)` in such text when it stands inside double quotes. Never write it into a command: fill a variable from a quoted heredoc and pass the variable, both in one shell call.

```bash
# For each finding that has to be fixed:
IFS= read -r -d '' body <<'RDM_TEXT' || true
<finding>
RDM_TEXT
"${RDM_BIN:-rdm}" review comment <id> --gating --body "${body%?}" --no-edit --project rdm
```

```bash
IFS= read -r -d '' body <<'RDM_TEXT' || true
<what was compared>
RDM_TEXT
"${RDM_BIN:-rdm}" review submit <id> --verdict <approve|request-changes> --body "${body%?}" --no-edit --project rdm
"${RDM_BIN:-rdm}" commit -m "docs(plan): review the rebased branch of <item>"
```

Do not use `body=$(cat <<'RDM_TEXT' …)`: the bash 3.2 of macOS cannot parse it when the text has an apostrophe. When the text has a line `RDM_TEXT`, choose another delimiter. The same holds for any other text you did not write, such as a file name, and for what of it you put into the message of a commit.

After `request-changes`, commit the fix on top and run the checks. Then close the review, and have the same reviewer judge the fix in a follow-up, `review start --on change/<new head> --follows <id> --rechecked rdm:review/<id>#c<n>`:

```bash
"${RDM_BIN:-rdm}" review update <id> --comment <n> --status addressed --applied-commit <sha> --project rdm
"${RDM_BIN:-rdm}" review update <id> --state addressed --project rdm
```
