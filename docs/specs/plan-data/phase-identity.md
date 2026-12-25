# Phase identity

A phase is named by its file and ordered by a number in it. So a roadmap can be reordered without renaming a file, and a reference that names a phase by its file still finds it.

## Identity and order

The file `roadmaps/<roadmap>/<stem>.md` is the phase `<stem>`. `rdm phase create <slug>` writes `<slug>.md`. Any `.md` file in the directory but `roadmap.md` is a phase.

The field `phase` holds the position: the phases are in the order of this number. The `phases` list of the [roadmap file](roadmap-file.md#what-rdm-maintains) repeats the order. Only [splitting a roadmap](#splitting-a-roadmap) reads it from there.

A new phase gets the next number after the highest.

## Resolving an identifier

A command, a link or a review target can name a phase in several ways. The first that fits counts:

1. A number is the phase that has it in its `phase` field, and never a stem. Of two files with the same number, it is the first by name.
2. A stem is the file of that name.
3. `phase-<n>-<slug>` is also the file `<slug>.md`, whatever `<n>` is.

Older releases wrote `phase-<n>-<slug>.md`. Such a file keeps its name for good, and a roadmap can hold both kinds. It is found by its number or its whole stem, never by the bare `<slug>`.

```console
$ rdm phase show phase-9-design --roadmap auth
# Phase 1: Design
Stem: design
…
$ rdm phase show review --roadmap auth
error: phase not found: review
# exit 1
```

`roadmap` never names a phase, because `roadmap.md` is the roadmap itself.

## Stable references

A stem keeps naming the same phase. A number names whichever phase has it at the time of reading, which may be another one after a reorder. rdm itself writes stems, and a link written by hand should use one too.

## Reordering

| Command | What it does |
|---|---|
| `rdm phase renumber <phase> --to <n>` | Moves one phase, and numbers all of them from 1 without gaps |
| `rdm phase renumber --order <phase> …` | Sets the whole order. It names every phase once |
| `rdm phase split <phase> --slug <slug> --title <title>` | Adds a phase after the one named, or before it with `--before`, and numbers all of them from 1 |
| `rdm phase create <slug> --title <title> --number <n>` | If the number is taken, the new phase gets it, and that phase and all later ones move up by one |

Each takes `--roadmap <roadmap>`. They change the `phase` fields and the `phases` list, and rename or delete no file. If a command is refused, nothing was changed.

```console
$ rdm phase renumber build --to 1 --roadmap auth
#  Phase   Status       Difficulty  Model  Stem
1  Build   not-started  -           -      build
2  Design  not-started  -           -      design
```

Removing a phase with `rdm phase remove` leaves a gap in the numbers.

## Splitting a roadmap

`rdm roadmap split <roadmap> --phases <phase> … --into <slug> --title <title>` moves phases into a new roadmap. The files keep their names, and both roadmaps are numbered from 1.

The command takes the phases and their order from the `phases` list of the roadmap. So a phase that is missing there, such as one whose file was made by hand, cannot be moved, and keeps its number when it stays. [Reordering](#reordering) the roadmap first brings the list in line with the files, even if every phase stays in its place.

The roadmap is part of a phase's name. So references to the phases that stay are still right, and references to those that moved have to be changed by hand.

## Refused slugs

The slug of a new phase is refused when it could be taken for something else. This holds for `rdm phase create`, `rdm phase split` and `rdm promote`. Each exits with 1.

| Slug | Message | Cause |
|---|---|---|
| `roadmap` | `'roadmap' cannot be a phase slug …` | It is the file of the roadmap |
| `3`, `007`, `+3` | `'3' cannot be a phase slug …` | It names the phase with that number |
| `phase-3-build` | `'phase-3-build' cannot be a phase slug …` | It would take over a name of the phase `build` |
| `a/b` | `'a/b' cannot be a phase slug …` | It is no plain file name |
| `old`, beside `phase-3-old.md` | `phase slug 'old' is already claimed by the existing phase 'phase-3-old' …` | References written as `phase-<n>-old` could mean either |
| `build`, beside `build.md` | `'build' already exists …` | There is such a phase |

## Refused reorders

| Message | Cause | Exit |
|---|---|---|
| `position <n> is out of range …` | `--to` is more than the number of phases | 1 |
| `phase order leaves out '<phase>' …` | `--order` does not name every phase | 1 |
| `phase order lists '<phase>' more than once …` | `--order` repeats a phase | 1 |
| `phase order names '<phase>', which is not a phase of roadmap '<roadmap>' …` | `--order` names an unknown phase | 1 |
| `phase '<phase>' is done and cannot be split …` | Only an unfinished phase can be split. The same holds for `wont-fix` | 1 |
| `invalid phase selection: phase '<phase>' is not in roadmap '<roadmap>'` | `rdm roadmap split` names a phase that the roadmap's `phases` list does not have, even if its file is there | 1 |
| `invalid phase selection: cannot extract all phases …` | `rdm roadmap split` names every phase of the list | 1 |
| `phase not found: <phase>` | The list of the roadmap to split has a phase without a file | 1 |
