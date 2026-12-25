# Plan data

A plan repo is a git repository of markdown files that hold roadmaps, tasks, plans and reviews. These pages say how the files are written, named, linked and committed.

## The files

| Page | Covers |
|---|---|
| [Layout](layout.md) | Where each kind of file is, and what a name may be |
| [Frontmatter](frontmatter.md) | How rdm reads the YAML at the top of a file, and the form it writes |
| [Undeclared keys](undeclared-keys.md) | What happens to keys rdm does not know |
| [Reference fields](reference-fields.md) | Fields that name another document, and `rdm migrate links` |
| [Project](project-file.md) | `project.md` |
| [Roadmap](roadmap-file.md) | `roadmap.md` |
| [Phase](phase-file.md) | A phase of a roadmap |
| [Task](task-file.md) | A task, and the fingerprints of the deviations it stands for |
| [Plan](plan-file.md) | An implementation plan |
| [Review](review-file.md) | A review of a document or of code |
| [Review comments](review-comments.md) | The comments of a review, and where they are anchored |
| [Run](run-file.md) | The record of one autonomous run |

## Names, statuses and links

| Page | Covers |
|---|---|
| [Statuses](statuses.md) | The statuses of phases, tasks and plans, and what a change of status sets |
| [Phase identity](phase-identity.md) | How a phase is named, numbered and reordered |
| [Tags](tags.md) | Setting, matching and counting tags |
| [Links](links.md) | The `rdm:` links a document can hold |
| [Link resolution](link-resolution.md) | `rdm link resolve`, `list` and `check` |
| [Backlinks](backlinks.md) | What references a document or a commit |
| [Code annotations](code-annotations.md) | What annotates a source file |

## Citations and tours

| Page | Covers |
|---|---|
| [Citations](citations.md) | Citing a document section from a code comment |
| [Citation lookup](citation-lookup.md) | `rdm citation` |
| [Tours](tours.md) | What `rdm tour` compares, and where each changed line goes |
| [Tour contents](tour-contents.md) | What a tour shows |
| [Tour bounds](tour-bounds.md) | How large a tour gets, and what is left out |
| [Tour output](tour-output.md) | The text, the JSON, the page and the errors of a tour |

## Sessions, commits and settings

| Page | Covers |
|---|---|
| [Sessions](sessions.md) | Which session a command belongs to |
| [Changesets](changesets.md) | What rdm records of each session's writes |
| [Commit, status and discard](commit-and-discard.md) | How a write becomes a commit, or is dropped |
| [Configuration](configuration.md) | Every key, where it is set and which value wins |
| [Repo requirements](repo-requirements.md) | What a plan repo asks of the rdm that opens it |

## The example plan repo

The examples run in the plan repo this script makes, each page in a fresh copy. The working directory holds the plan repo, `plans/`, and the source repository of its project, `code/`.

```sh setup
export RDM_ROOT="$PWD/plans" RDM_SESSION=example

# The source repository: one document, one citation of it, and a branch.
git init -q -b main code
mkdir code/docs code/src
cat > code/docs/login.md <<'END'
# Login

## Refuse a locked account

A locked account cannot log in, whatever the password.

## Count failures

Five wrong passwords lock the account.
END
cat > code/src/login.rs <<'END'
struct Login { failures: u32 }

impl Login {
    // docs/login.md#refuse-a-locked-account
    // Checked before the password, so the answer does not depend on it.
    fn refuse(&self) -> bool {
        self.failures > 5
    }
}
END
git -C code add .
git -C code commit -q -m "Add login"
git -C code checkout -q -b fix-limit
sed -i.bak 's/> 5/>= 5/' code/src/login.rs
rm code/src/login.rs.bak
git -C code commit -q -a -m "Lock on the fifth failure"
git -C code checkout -q main

# The plan repo.
rdm init --default-project demo
rdm project update demo --source-repo "$PWD/code"
rdm roadmap create auth --title "Auth" --no-edit
rdm phase create design --title "Design" --no-edit --roadmap auth
rdm phase create build --title "Build" --no-edit --roadmap auth
rdm task create fix-login --title "Fix login" --no-edit
rdm commit -m "Example plans"
```
