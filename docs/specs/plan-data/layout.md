# Layout of a plan repo

A plan repo keeps each document in a markdown file of its own. The path says what kind of document it is and what it is called, so no index is needed to find one.

## Directories

```
<plan repo>/
├── rdm.toml                      settings of the repo
└── projects/<project>/
    ├── project.md                the project
    ├── roadmaps/<roadmap>/
    │   ├── roadmap.md            the roadmap
    │   └── <phase>.md            one file for each phase
    ├── tasks/<task>.md
    ├── plans/<plan>.md
    ├── reviews/<id>.md
    ├── runs/<id>.md
    └── archive/roadmaps/<roadmap>/
        ├── roadmap.md
        └── <phase>.md
```

Every file with the extension `.md` directly in one of these directories is read as a document of that kind. One that has no [frontmatter](frontmatter.md) stops the commands that list the directory. Files with another extension, and files in directories not shown here, are left alone.

A directory of `projects/` without a `project.md` is not a project.

## Names

The name of a file or directory, without `.md`, is the name of the document. Commands and [links](links.md) use it, and it never changes, also when the title does. The names of projects, roadmaps, phases, tasks and plans are chosen by whoever creates them, and are called slugs. rdm makes the ids of reviews and runs from the time in UTC and four random characters, such as `2026-03-14-0930-a1b2`.

Write a slug in lower case with hyphens: `fix-login`. rdm refuses only what it cannot tell apart:

- an empty slug, and one that is in use;
- `task`, `plan`, `src` and `change` as the slug of a roadmap, because references begin with these words;
- some [slugs of phases](phase-identity.md#refused-slugs).

It does not check that a slug fits in one file name. A roadmap or a task whose slug holds a `/` is written, and is then in no list and cannot be linked.

```console
$ rdm roadmap create src --title "Source" --no-edit
error: 'src' is a reserved prefix and cannot be used as a roadmap slug
# exit 1
```

## Archived roadmaps

`rdm roadmap archive <slug>` moves the roadmap and its phases to `archive/`, with their names. Every phase has to be `done` or `wont-fix`, unless `--force` is given. `rdm roadmap unarchive <slug>` moves them back, unless a roadmap of that name exists again.

`rdm roadmap list --archived` lists archived roadmaps, and `rdm phase history` shows the history of their phases. `rdm migrate links` rewrites their references too. The other commands do not look in the archive: an archived roadmap cannot be shown, changed or searched for, and [a link to it is broken](link-resolution.md#what-fails-a-check). Plans, reviews and runs that name it can still be listed by its name.

## Dates

A date is `YYYY-MM-DD`, in the time zone of the machine that wrote it. A date with a time after it is refused. The times in a review or a run are RFC 3339 in UTC, such as `2026-03-14T09:30:00.123456Z`. One with another offset is read, and written back in UTC.

## Index files

rdm writes no index. `rdm list --format markdown` prints a table of the roadmaps.

An `INDEX.md` in a plan repo is a file like any other that rdm does not own. It may be left from an rdm that wrote them. Such a repo can also have two settings of a merge driver called `rdm-index`, which no longer exists:

- `merge=rdm-index` in `.gitattributes`. Without the setting below, git ignores it.
- The section `merge.rdm-index` in `.git/config`. With both, git runs a command that is not there. The merge then stops with only your own side in the file and no conflict markers, so the incoming lines are easily lost.

`git config --remove-section merge.rdm-index` removes the second, and with it the danger.
