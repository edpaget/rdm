# Landing reviewed work (`rdm-land`) & pruning worktrees

The autonomous-execution skills drive a roadmap (or task) to `reviewed` on its
own `roadmap/<slug>` / `task/<slug>` worktree branch, but they deliberately
**never touch `main`**. `rdm-land` is the landing tail: it integrates one
`reviewed` item into `main` with **linear history**, then cleans up after it.
`rdm worktree prune` is the batch broom that removes worktrees whose plan item is
already `done`.

## The land flow

`rdm-land` takes a single **item ref** (`<roadmap>/<phase>`, `task/<slug>`, or a
bare `<roadmap>`) and runs:

1. **Read item status** — confirm the item is `reviewed`.
2. **Update `main`** — refresh `main` in the **primary** worktree, but only if it
   tracks an upstream (`git -C <primary> pull --ff-only`). rdm's worktree model
   is local-only by default: branches are cut from the local `main`, so when
   there is no upstream this step is skipped — `main` is already the rebase base.
3. **Rebase the item's branch onto `main`** — from inside the item's worktree,
   `git rebase main` (no `git checkout main` — see the worktree note below).
4. **Re-run the CI-equivalent checks** on the rebased branch. There is no
   universal command — `rdm-land` discovers what "CI-equivalent" means for the
   consuming repo, in order: (a) its CI config (e.g. `.github/workflows/`,
   `.circleci/config.yml`, `.gitlab-ci.yml`); failing that, (b)
   `docs/principles.md`; failing that, (c) `CLAUDE.md` / `AGENTS.md` in the
   project root. Whatever checks that source names are what get run. If none
   of the three sources name any checks, `rdm-land` does not skip this step —
   it aborts and escalates instead (see "Abort and escalate" below).

   This repo's own concrete instance of that rule, discovered from
   `.github/workflows/ci.yml`, is:
   ```bash
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo nextest run
   cargo test --doc --workspace
   cargo nextest run --profile suite-hygiene
   ```
5. **Fast-forward `main`** — advance `main` from the primary worktree where it is
   checked out: `git -C <primary> merge --ff-only <branch>`.
6. **Mark the landed item(s) `done` directly** — read the landed tip
   (`git -C <primary> rev-parse main`) and run
   `rdm phase update <phase> --status done --commit <sha>` (or the `task`
   variant) for every item in the target set. A roadmap branch is shared, so
   both a bare-roadmap land and a `<roadmap>/<phase>` land cover every phase
   that was `reviewed` on the branch — the named phase included — each
   recorded with the same landed tip; only a `task/<slug>` land is a true
   single-item write, since a task's branch isn't shared — see "The
   linear-history guarantee" below for why. Each of those calls only stages
   its change, so once the loop finishes, land the batch with a single
   session-scoped
   `rdm commit -m "chore(plan): mark <item(s)> done after landing"` —
   otherwise the completion record stays in this session's own changeset,
   invisible to other clones and lost if the session is later discarded.
7. **Clean up** — `rdm worktree remove <item> --delete-branch` for this item, or
   `rdm worktree prune` for batch cleanup of all already-`done` items.

> **Worktree topology.** rdm uses one worktree per roadmap: the item's branch
> lives in a *linked* worktree while `main` stays checked out in the **primary**
> worktree (the first entry in `git worktree list` — `<primary>` above). git
> refuses to check out a branch already checked out elsewhere, so landing never
> runs `git checkout main` from the item worktree — it rebases in place (`main`
> is a readable ref) and fast-forwards `main` via `git -C <primary>`.

### Preconditions (all must hold)

Landing checks these before touching `main`, and **aborts** if any fail:

- the item is `reviewed`;
- the worktree is clean (no uncommitted changes);
- the CI-equivalent checks pass **on the rebased branch** (step 4).

## The linear-history guarantee

`main` only ever advances by a **fast-forward**: rebase onto `main`, then
`git merge --ff-only`. A fast-forward produces **no merge commit**, so history
stays linear. If a fast-forward is not possible, that is a signal to abort — never
fall back to a merge commit and never force.

After the fast-forward, `rdm-land` marks the landed item(s) `done` itself —
`rdm phase update`/`task update --status done --commit <sha>`. For a **roadmap-
scoped** land — bare `<roadmap>` or `<roadmap>/<phase>` — every `reviewed`
phase in the target set is recorded with the **same** commit: the landed
tip, not each phase's own last commit. This is not just a simplification:
the roadmap branch is shared, so `<roadmap>/<phase>`'s own fast-forward can
carry other reviewed phases' commits past the one that was named, making
"the item's own last commit" an unsound label for a roadmap-scoped land in
the first place. Attributing each phase's own distinct last commit also
turns out not to be sound in general even when it can be isolated — a
phase's approving change-review head can be wrong when the phase was
finalized by a commit made *after* that review (e.g. under an operator's
`--override-gate`), and a phase-start record (`started_head`) is not
reliably populated for every phase — so the landed tip, which can never cite
a wrong, unlanded, or nonexistent commit, is used for every phase instead.
Only a `task/<slug>` land needs none of this: a task's branch is not shared,
so the landed tip *is* that task's own last commit, since the fast-forward
advances by exactly its un-landed work.

**Landing by hand.** A land done without `rdm-land` marks the item done the
same way, explicitly: `rdm phase update <phase> --roadmap <roadmap> --status
done --commit <sha>` (or `rdm task update <slug> --status done --commit
<sha>`), followed by `rdm commit`. Nothing marks an item done from a commit
message.

## Safety posture — explicit, opt-in only

Landing is the one step that **writes to `main`**, so it is gated:

- It runs **only on explicit invocation** — when you run `/rdm-land`, or when
  [`rdm-autopilot`](./autonomous-loop.md) is given its opt-in `--land` flag
  (default OFF).
- It **never auto-lands**. Nothing in the normal review flow reaches `main` on
  its own; reviewed work waits on its branch until a human (or an explicitly
  `--land`-enabled run) lands it.

## Abort and escalate (never force-merge)

On a **rebase conflict**, **failing checks**, or **no CI-equivalent checks
determinable**, `rdm-land`:

- runs `git rebase --abort` (or `git merge --abort`) to restore the branch's
  pre-landing state;
- leaves the worktree **intact** — never `git reset --hard`, force-push,
  force-merge, or discard work;
- surfaces an actionable escalation per
  [`docs/escalation-protocol.md`](./escalation-protocol.md): which precondition
  or step failed, the conflicting files or failing check, and that `main` was
  left untouched. The item stays `reviewed`, ready for a human to resolve and
  re-run landing.

## `rdm worktree prune`

Once items are `done`, their worktrees are dead weight. `prune` removes every
rdm-managed worktree whose plan item resolves to `done`, in one invocation:

```bash
rdm worktree prune                  # remove all done worktrees
rdm worktree prune --delete-branch  # also delete their (merged) branches
rdm worktree prune --dry-run        # report what would be removed, change nothing
rdm worktree prune --force          # prune even dirty done worktrees
```

A done item's status is resolved the same way `rdm next` computes it: a phase is
done when its status is `done`; a task when its status is `done`; a bare roadmap
when every one of its phases is terminal. Non-done worktrees are never
candidates. Dirty worktrees are skipped unless `--force`, so in-flight work is
never silently discarded. `--delete-branch` defaults **off**, matching
`rdm worktree remove`.

The single-item `rdm worktree remove <item> --delete-branch` (run by `rdm-land`
at the end of a successful landing) and the batch `rdm worktree prune` (for
end-of-run cleanup) are complementary: the former tidies the item you just
landed; the latter sweeps everything that has since reached `done`.

## See also

- [`docs/autonomous-loop.md`](./autonomous-loop.md) — the `rdm-autopilot` driver
  whose opt-in `--land` flag invokes this flow.
- [`docs/escalation-protocol.md`](./escalation-protocol.md) — the shared rule for
  what escalates and how parked escalations are recorded and resumed.
