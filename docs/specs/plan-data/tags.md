# Tags

A tag is a free label on a roadmap, a phase or a task, such as `bug` or `auth`. It finds related work across roadmaps. Every command that takes a tag compares it exactly.

## Setting

`--tags` takes a list separated by commas. A tag can hold any other character. Spaces around a tag are removed, and so are empty and repeated tags.

| Command | What it does |
|---|---|
| `rdm task create <task> --title <title> --tags bug,ui` | Creates the task with tags |
| `rdm task update <task> --tags bug,ui` | Replaces all tags |
| `rdm task update <task> --add-tag bug --remove-tag ui` | Adds and removes single tags. A tag to remove that is not there is ignored |
| `rdm task update <task> --tags ""` | Removes all tags |

`rdm roadmap` and `rdm phase` take the same options. `--tags` cannot be combined with `--add-tag` or `--remove-tag`.

```console
$ rdm task update fix-login --tags bug,ui --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm task update fix-login --add-tag auth --remove-tag ui --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm task show fix-login
# Fix login
…
Tags: bug, auth
```

A document without tags has no `tags` field, unless `tags: []` was written by hand. [Promoting a task](undeclared-keys.md#promoting-a-task) gives its tags to the new phase.

## Matching

`Bug` and `bug` are two tags. A filter with several tags finds what has all of them. What has no tag matches no filter.

There is no list of allowed tags, no hierarchy, and no command that renames a tag everywhere. Lower-case words joined by `-` are the usual form, as in `tech-debt`.

## Finding

| Command | What it finds |
|---|---|
| `rdm search "" --tag <tag>` | Roadmaps, phases and tasks, in any status |
| `rdm task list --tag <tag>` | Tasks that are not finished. `--status all` adds the others |
| `rdm roadmap list --tag <tag>` | Roadmaps that are not archived, or with `--archived` those that are |

Give `--tag` more than once to ask for several tags. A comma is not a separator here. With a query in place of `""`, `rdm search` looks for it only among what has the tags. It looks in all projects, also when there is a default project. `--project <project>` limits it to one.

```console
$ rdm phase update build --roadmap auth --tags bug --no-edit
Updated 'build' → not-started
$ rdm task update fix-login --tags bug,ui --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm search "" --tag bug
#  Type   Title      Identifier  Snippet
1  phase  Build      auth/build  Build
2  task   Fix login  fix-login   Fix login
$ rdm search "" --tag bug --tag ui
#  Type  Title      Identifier  Snippet
1  task  Fix login  fix-login   Fix login
```

`rdm phase list` cannot filter by tag. The [HTTP server](../../rest-api.md#endpoints) can filter phases too.

Where JSON output has the tags of a document, they are an array `tags`, which is left out when the document has no such field.

## Counting

`rdm tag list` counts the tags of a project's roadmaps and tasks, in any status, the most used first. It counts neither those of phases nor those of archived roadmaps.

```console
$ rdm task update fix-login --tags bug,ui --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm roadmap update auth --tags bug --no-edit
Updated roadmap 'auth'.
$ rdm tag list
Tag  Count  Roadmaps  Tasks
bug  2      1         1
ui   1      0         1
```

## Quick filters

The web pages that list roadmaps, phases and tasks can show links that filter the page by one tag. The first of these that is set decides which, and replaces the others:

1. `--quick-filter <label>:<tag>` of `rdm serve`, once for each link.
2. `RDM_SERVER_QUICK_FILTERS`, with a list such as `Bugs:bug,UI work:ui`. An empty value counts as not set.
3. The key `server.quick_filters`, with the same form of list. `rdm config set server.quick_filters ""` removes them.

The first two are read when the server starts, the key at each request. The key can only be set in the [plan repo's configuration](configuration.md#keys), where it is stored as a list:

```toml
[[server.quick_filters]]
label = "Bugs"
tag = "bug"
```

While a filter is on, its link is marked and a link `All` takes it off.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `the argument '--tags <TAGS>' cannot be used with '--add-tag <ADD_TAG>'` | Both are given | 2 |
| `'server.quick_filters' can only be set in repo config …` | `rdm config set --global` | 1 |
| `invalid value '<value>' for 'server.quick_filters' …` | An entry has no label or no tag | 1 |
