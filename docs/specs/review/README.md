# Review

Work in rdm is reviewed twice: its plan before it is done, and its code before it lands. These pages say which rules a reviewer judges by, how a review is written and closed, what a project can require before it calls work `reviewed`, and how that work reaches the main branch.

[Review file](../plan-data/review-file.md) and [review comments](../plan-data/review-comments.md) say how a review is stored.

## Guidance

| Page | Covers |
|---|---|
| [Guidance documents](guidance-documents.md) | The files in which a project states its rules |
| [Guidance selection](guidance-selection.md) | `rdm guidance list` and `show`, which pick out the ones that apply |
| [Sweep units](sweep-units.md) | `rdm guidance units`, which ranks where to look for broken rules |

## Reviews

| Page | Covers |
|---|---|
| [Review lifecycle](review-lifecycle.md) | A review from draft to closed |
| [Document anchors](document-anchors.md) | The place in a document that a comment is about |
| [Code anchors](code-anchors.md) | The place in a change that a comment is about |
| [Drift](drift.md) | How rdm says that such a place has changed since |
| [Comment targets](comment-targets.md) | What a comment links to, and how exactly |

## Reviews of a change

| Page | Covers |
|---|---|
| [Change reviews](change-reviews.md) | Reviewing commits instead of a document |
| [Follow-ups](follow-ups.md) | Reviewing what was committed since an earlier review |
| [Gating comments](gating-comments.md) | Comments that hold a change back, and findings that are settled |
| [Review source](review-source.md) | Which commits belong to a phase or task |
| [Pending reviews](pending-reviews.md) | What waits for a review, and what is blocked |
| [Source repository](source-repository.md) | Which repository rdm reads for all this |

## From `reviewed` to landed

| Page | Covers |
|---|---|
| [The gate for `reviewed`](reviewed-gate.md) | When rdm refuses the status `reviewed` |
| [Gate settings](gate-settings.md) | Turning the gate on, and the override |
| [Verification](verify-gate.md) | `rdm verify`, which runs the project's own check |
| [Landing](landing.md) | Bringing reviewed work to the main branch |
| [Landing check](land-check.md) | Whether the branch of a roadmap or task can land |
| [Roadmap reviews](roadmap-reviews.md) | One review for all phases of a branch that was rebased |
| [Worktrees](worktrees.md) | `rdm worktree`, a checkout for each task and roadmap |

## The example repositories

The examples run in the repositories this script makes, each page in a fresh copy. The working directory holds the plan repo, `plans/`, the source repository of its project, `code/`, and a worktree of the task `fix-login`, `code__worktrees/task-fix-login/`. The task has an approved plan, and its branch one commit.

```sh setup
export RDM_ROOT="$PWD/plans" RDM_SESSION=example
git init -q -b main code
mkdir -p code/docs/guidance code/src
cat > code/docs/guidance/testing.md <<'END'
---
title: Testing
kind: practice
stages: [implement, review]
scope: ["src/"]
reviewers: [tests]
---

### TDD-1 — Write the failing test first

A change of behavior starts with a test that fails without it.
END
cat > code/docs/guidance/trust.md <<'END'
---
title: Threat model
kind: premise
trust_model: true
stages: [plan, implement, review]
---

### TRUST-1 — Plan-repo writers are trusted

Whoever can write to the plan repo is trusted.
END
cat > code/src/login.rs <<'END'
struct Login { failures: u32 }

impl Login {
    fn refuse(&self) -> bool {
        self.failures > 5
    }
}
END
git -C code add .
git -C code commit -q -m "Add login"
rdm init --default-project demo
rdm project update demo --source-repo "$PWD/code"
rdm roadmap create auth --title "Auth" --no-edit
rdm phase create design --title "Design" --no-edit --roadmap auth
rdm phase create build --title "Build" --no-edit --roadmap auth
rdm task create fix-login --title "Fix login" --no-edit --body "Lock the account after some wrong passwords.

The check is in \`src/login.rs\`."

# An approved plan for the task, and one commit in the worktree of the task.
rdm plan create lock --title "Lock on the fifth failure" --implements task/fix-login --body "Compare with five." --no-edit
review=$(rdm review start --on plan/lock --no-edit --format json | jq -r .id)
rdm review submit $review --verdict approve --body "Ready." --no-edit
rdm commit -m "Example plans"
(cd code && rdm worktree add task/fix-login)
sed -i.bak 's/> 5/>= 5/' code__worktrees/task-fix-login/src/login.rs
rm code__worktrees/task-fix-login/src/login.rs.bak
git -C code__worktrees/task-fix-login commit -q -a -m "Lock on the fifth failure"
```
