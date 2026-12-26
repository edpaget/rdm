# Reproductions

A defect is confirmed by running its reproduction, with the rights of the user. Nothing is run until [the caller says](../../decisions/reproductions-are-asked-for.md) that the code comes from the project's own writers.

## Who allows it

The caller states that every commit under review was written by someone who can push to the project's source repository, or by an agent working for one. For an outsider's change, a pull request under review included, [it must not say so](../../standards/threat-model.md#trust-3--source-text-from-a-projects-outside-contributors-is-not-trusted). The caller of a [sweep](sweep.md) states the same of all code at the swept commit.

| Caller | Says so with | Reproductions run |
|---|---|---|
| The skill `rdm-dispatch-phase`, and through it `rdm-do` and `rdm-autopilot` | `worktreeId` | Always |
| The skill `rdm-review` | `--run-reproductions`, or a yes to its question | Only then |
| A direct call of `rdm-wf-review-refute-fix` for a phase or task | `worktreeId` | Only then |
| The same without a phase or task | Nothing. `worktreeId` is refused | Never |
| The skill `rdm-sweep` | `--run-reproductions` | Only then |
| A direct call of `rdm-wf-standards-sweep` | `worktreeId` | Only then |
| A code review on Codex | `executeReproductions: true` | Only then |
| The review of a document | Nothing | Never. Its refuters read |

Broken rules and structural problems are checked in every case, because that takes no more than reading.

## What a refuter runs

The refuter reads each command first. It is told not to run one that writes outside the worktree and temporary directories, uses the network or credentials, or acts on another repository. Such a one is `could-not-run`, as is one that takes too long. A reproduction that needs a plan repo has to make one of its own.

On [Codex](codex-runtime.md#reproductions) the refuter runs in a sandbox that can write to the worktree and to temporary directories, and has no network. Elsewhere rdm sets up no sandbox, and only what the refuter was told keeps a command within these bounds.

## The worktree

The refuters of a review share one worktree of the reviewed commit, and use it one after the other. `rdm worktree throwaway <id> --head <commit>` makes it, and prints its path. The same command run again resets it:

- tracked files are as they were in the commit;
- untracked files are gone;
- ignored files, such as those of a build, stay.

```console
$ git init -q code && cd code && echo "Five tries" > login.txt && git add login.txt && git commit -q -m "Start"
$ rdm worktree throwaway review-1 --head $(git rev-parse HEAD)
<dir>/code__worktrees/throwaway-review-1
$ echo "Six tries" > ../code__worktrees/throwaway-review-1/login.txt
$ rdm worktree throwaway review-1 --head $(git rev-parse HEAD)
<dir>/code__worktrees/throwaway-review-1
$ cat ../code__worktrees/throwaway-review-1/login.txt
Five tries
$ rdm worktree throwaway-remove review-1
Removed throwaway worktree review-1
```

`<id>` has 1 to 64 lower-case letters, digits and `-`, and does not begin with `-`. In a call of the workflow it is `worktreeId`, with a new one for each call. `--source <dir>` names a checkout of the repository when the command runs elsewhere.

In Claude Code and [pi](pi.md#tools) the refuter resets the worktree before it begins, and the caller removes it when the review is over. The result has the command for that in `worktreeCleanupScript`. On Codex rdm's runtime does both. One that was left behind is removed when another is made in the repository more than a day later. `rdm worktree list` does not show such worktrees.

Branches, commits and stashes made in the worktree stay in the repository, since a worktree shares them with it.

## When it cannot be made

A defect whose reproduction was not run is `could-not-run`, and `found` has the reason. Unless a confirmed finding makes the outcome `rework`, one such defect is enough for [`escalated`](outcomes.md#what-follows). This is so too when the caller allowed nothing: the reason then names the argument that would allow it. In a [sweep](sweep.md#what-is-only-reported) such a defect is only reported.

| Message | Cause | Exit |
|---|---|---|
| `'<id>' is not a throwaway worktree id …` | The id has another form | 1 |
| `'<text>' is not the full id of a commit in this repository …` | `--head` is a name, a short id, or a commit the repository does not have | 1 |
| `throwaway worktree '<id>' is at <sha>, not <sha> …` | The id is in use for another commit | 1 |
| `<dir> is not a throwaway worktree rdm created, and was left alone …` | Something else is in its place | 1 |
| `not inside a git repository: <dir>` | There is no repository where the command runs | 1 |

`rdm worktree throwaway-remove` with an id that names nothing prints `No throwaway worktree <id>.` and exits with 0.
