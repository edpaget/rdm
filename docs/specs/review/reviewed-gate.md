# The gate for `reviewed`

A project can have rdm refuse the status `reviewed` until there is a record that the work was planned and reviewed. If one of the records is missing, the refusal says which, and how to add it. The gate is off until [`gates.reviewed`](gate-settings.md) turns it on.

## Conditions

`rdm phase update` and `rdm task update` write the status `reviewed` when all of these hold:

1. **A plan.** An [implementation plan](../plan-data/plan-file.md) that `implements` the item is `approved`.
2. **A review.** A [change review](change-reviews.md) of that plan has the verdict `approve`, and [counts](#which-review-counts).
3. **A clean worktree.** The [worktree](#the-worktree) of the item, if it has one, has no uncommitted changes.

Writing `reviewed` on an item that is `reviewed` already is checked again. No other status is checked, `done` included.

Plans and reviews count as soon as they are written, before `rdm commit`. rdm checks what the records say, and not whether the review was a good one.

## The order of the checks

The first condition that fails is the one that is reported. So a missing plan is reported before a missing review, and an outdated review before a dirty worktree.

```mermaid
flowchart TD
    start(["--status reviewed"]) --> over{"--override-gate?"}
    over -- no --> plan{"Is there an approved plan?"}
    plan -- no --> r1["no approved implementation plan …"]
    plan -- yes --> head{"Is an approving review of the HEAD of the worktree?"}
    head -- "there is none" --> r2["no approving change review …"]
    head -- "another HEAD" --> r3["… was recorded at HEAD …"]
    head -- yes --> chain{"Is it a full review, or is its chain whole?"}
    chain -- no --> r4["… its chain back to a full review is broken …"]
    chain -- yes --> read{"Can the worktree be read?"}
    over -- yes --> read
    read -- no --> r5["… could not be inspected …"]
    read -- yes --> clean{"Is it clean?"}
    clean -- no --> r6["… has uncommitted changes …"]
    clean -- yes --> ok(["reviewed is written"])
```

With several approved plans, or several reviews of one, any that passes is enough. When none does, a broken chain is reported before an outdated review.

rdm reads the plans of the project first, and then its reviews if there is an approved plan. A file among them that cannot be read [is refused](#refusals) at that point, even if it is about another item.

If the worktree cannot be read, its `HEAD` is not compared either. The plan and the review are then checked first, and the worktree refused after them.

## Which review counts

- Its state is `submitted` or `addressed`. A `dismissed` review does not count: whoever dismissed it took the approval back.
- Its `head` is the `HEAD` of the worktree. A commit made after the approval makes it outdated, whatever is in the commit. Without a worktree to compare with, any `head` will do.
- If it is a [follow-up](follow-ups.md), its [chain](#follow-up-chains) has to be whole.

When several reviews are outdated, the refusal names the last one of a chain, so that a follow-up can be started from it.

## Follow-up chains

A follow-up approves only the commits since the review before it. So rdm goes from it through each review that is followed, back to one that follows none, the full review. Each followed review has to meet these, and the first that is not met is reported:

1. It exists, and is not in the chain twice.
2. It is a change review of the same plan.
3. Its verdict is `approve`, or `request-changes` with at least one [gating comment](gating-comments.md).
4. It is `addressed`, and so has no open comment.
5. The review that follows it begins at its `head`, so that no commit is left out.
6. Each of its gating comments is in `rechecked` of the newest review of the chain. That an earlier follow-up checked it is not enough, since a later commit can bring a problem back.

rdm does not check whether the full review covered all commits of the item.

## The worktree

It is the worktree of the task, or of the phase's roadmap, that [`rdm worktree`](worktrees.md) made in the repository the command runs in. With [`--source`](review-source.md#binding-a-status-change) it is the one that is named, wherever the command runs.

- **Clean** means that `git status` shows nothing. By default it shows changed, staged and untracked files. If git is configured to hide untracked ones, they do not refuse the item. Ignored files do not either.
- **The phases of a roadmap share a worktree.** A file changed for another phase refuses this one too. The refusal names the files, up to 20.
- **A worktree that cannot be read is not clean.** When git still lists it, but no branch or another one is checked out, or git cannot say what changed, the item is refused.

There is nothing to compare when the item has no worktree, or when the command runs outside the source repository without `--source`. A worktree also counts as none when its directory is gone or cannot be opened, or when the `.git` file in it is missing or damaged, whatever else is there. Then the plan and the review are checked, and `HEAD` and the uncommitted changes are not. [What is not checked](gate-settings.md#what-is-not-checked) lists more such cases.

## Asking for the approvals

The operation `gate.approvals` answers whether the gate is on or not, and compares no `HEAD`. It takes the `project` and a list of `items`. For each item it lists the change reviews that approve it and were not dismissed, oldest first. For a phase or task these are the reviews of all its plans, whatever their status. For a roadmap they are [the reviews that name it](change-reviews.md#the-plan-it-implements).

| Key | Holds |
|---|---|
| `review`, `submitted` | The id, and when it was submitted |
| `head` | The commit it approves up to |
| `base` | Where the full review of its [chain](#follow-up-chains) begins. Absent if none was recorded |
| `broken` | Why the chain is not whole, instead of `base` |

## Refusals

These need the gate [turned on](gate-settings.md#turning-it-on). A refusal about `HEAD` or the worktree also needs a command that runs in the source repository, or has `--source` and what goes with it. With `--source`, [the refusals of a review source](review-source.md#refusals) come before all of these, and replace those about a worktree that cannot be read.

All but those of the last table begin with `refusing to mark <item> reviewed: `, where the one about uncommitted changes has `this item` for `<item>`. [`--override-gate`](gate-settings.md#the-override) passes over all but those about the worktree, in the third table.

| Message | Cause | Exit |
|---|---|---|
| `no approved implementation plan implements it …` | No plan names the item in `implements`, or none of them is `approved`: they are drafts, sent back or superseded | 1 |
| `no approving change review implements plan/<plan> …` | The approved plan has no review of a change with the verdict `approve`, or that review was dismissed | 1 |
| `no approving change review implements any of its <n> approved plans …` | The same, for an item with several approved plans | 1 |
| `the approving change review <id> was recorded at HEAD <sha> but the checkout is at HEAD <sha> …` | The worktree got a commit after the approval | 1 |

The next ones are about a follow-up that approves the `HEAD`. They go on with `the approving change review <id> is a follow-up, and its chain back to a full review is broken at review <id>: `. Some causes are an edit by hand of a [review file](../plan-data/review-file.md), `projects/<project>/reviews/<id>.md` in the plan repo.

| Message | Cause | Exit |
|---|---|---|
| ``it is `submitted`, not `addressed` …`` | The followed review approved, or asked for changes with a gating comment, and was not closed | 1 |
| ``it is `dismissed`, not `addressed` …`` | The followed review approved, or asked for changes with a gating comment, and was dismissed | 1 |
| ``its verdict is `comment`, not `approve` …`` | The followed review was submitted with the verdict `comment`, whether it was closed or not | 1 |
| ``it has no verdict, not `approve` …`` | The followed review was not submitted | 1 |
| ``its verdict is `request-changes`, but it marks no comment as `gating` …`` | The followed review asked for changes, and none of its comments is gating, whether it was closed or not | 1 |
| `review <id> does not record that it checked its gating comments again: …` | The followed review, closed as `addressed`, has a gating comment that the last follow-up does not name in `--rechecked` | 1 |
| `review <id> follows it, but no such review exists …` | The followed review was deleted with `--force` | 1 |
| ``it is already part of the chain, so the `follows` records form a cycle …`` | `follows` in the file of the follow-up was edited by hand, and names the review itself, or one that leads back to it | 1 |
| `it is not a change review implementing plan/<plan> …` | `implements` in the file of the follow-up was edited by hand, and names another approved plan of the item than the followed review does. With any other plan, the follow-up is no review of the item | 1 |
| `review <id> follows it from base <sha>, but it was recorded at HEAD <sha> …` | `base`, under `target` in the file of the follow-up, was edited by hand, and is not the `head` of the followed review | 1 |
| `review <id> follows it from no recorded base, but …` | `base`, under `target` in the file of the follow-up, was removed by hand | 1 |

| Message | Cause | Exit |
|---|---|---|
| `worktree <dir> has uncommitted changes: <files> …` | A file in the worktree is changed, staged or untracked | 1 |
| `its worktree could not be inspected (the registered checkout <dir> is in detached-HEAD state …` | `git checkout --detach` was run in the worktree | 1 |
| `its worktree could not be inspected (the registered checkout <dir> was registered on branch '<branch>' but is now on '<branch>' …` | Another branch is checked out in it | 1 |
| `its worktree could not be inspected (git error: …` | git cannot answer, as when the branch has no commit after `git checkout --orphan <branch>` | 1 |

| Message | Cause | Exit |
|---|---|---|
| `document is missing frontmatter delimiters (---)` | A file in `plans/` or `reviews/` of the project has lost its frontmatter, whichever item it is about | 1 |
| `failed to parse frontmatter in <file>: …` | Such a file has frontmatter that is not valid, for example without a required field | 1 |

Other faults have messages of their own, such as `I/O error: …` for a file that cannot be opened.
