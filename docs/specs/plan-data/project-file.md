# Project file

`projects/<project>/project.md` makes a directory a project. `rdm project create <project>` writes it. Its body is free text.

## Example

```markdown projects/web/project.md
---
name: web
title: Web shop
source:
  repo: https://example.com/web.git
  default_branch: trunk
---

The shop and its admin pages.
```

```console
$ rdm project show web
# Web shop
Name: web
The shop and its admin pages.
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `name` | Yes | Text | The slug of the project, which is the name of its directory |
| `title` | Yes | Text | The title people read |
| `source` | No | A mapping of the two fields below | The repository with the project's code. Links to code, reviews of code, citations and guidance use it |
| `source.repo` | In `source` | A URL or a path | Where the repository is. With a URL, rdm reads the code only when the command runs in a checkout of it |
| `source.default_branch` | No | A branch | The default branch of that repository. Without it, [`default_branch`](configuration.md#keys) applies, except to [links](link-resolution.md#resolving), which take `main` |

`rdm project update <project> --source-repo <repo> --source-branch <branch>` sets `source`, and `--clear-source` removes it.
