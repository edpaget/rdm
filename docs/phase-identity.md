# Phase identity

A design record of how rdm names a roadmap phase, and why reorganizing a
roadmap never renames a file. The on-disk format itself is specified in
[`file-formats.md` § Phase Files](file-formats.md#phase-files); link
spelling in [`link-grammar.md`](link-grammar.md).

## Identity is the stem, order is `phase:`

A phase is the file `projects/<project>/roadmaps/<roadmap>/<stem>.md`. Its
**identity** is its stem — the file name without `.md` — and nothing else.
Its **position** in the roadmap is its `phase:` field, a number, and
nothing else. `rdm phase create <slug>` writes `<slug>.md`: the slug is the
stem, and the number lives only in the frontmatter.

Because the two are independent, changing a phase's position is an edit to
its `phase:` field, never a rename, and every reference that names the
phase by its stem keeps naming it.

## Resolution order

A phase identifier — in a command (`rdm phase show <id>`), a link
(`rdm:phase/<roadmap>/<id>`) or a review target (`phase/<roadmap>/<id>`) —
resolves through the phase kind's one `stem` alias, in this order:

1. **A number** names the phase whose `phase:` field holds it.
2. **An exact stem** names the phase stored under it.
3. **A legacy `phase-<n>-<slug>` identifier** names the bare `<slug>.md`
   phase, whatever `<n>` is. The number is ignored: a legacy stem's number
   need not be the phase's current one.
4. Otherwise the identifier **passes through** as a stem, which names no
   phase.

Code: `rdm_ext_roadmaps::io::resolve_phase_stem` (and
`resolve_archived_phase_stem` for an archived roadmap), over
`rdm_core::vocabulary::phase_stem_alias_form`, which says which form of
the alias an identifier is in, and `legacy_phase_remainder`, which strips a
`phase-<n>-` prefix.

## The alias runs one way

A legacy-spelled identifier finds a bare file — `phase-1-design` names
`design.md` — but a bare identifier never finds a legacy file: `design`
does not name `phase-1-design.md`.

The reverse would be ambiguous. Two legacy files can reduce to the same
bare form (`phase-1-design.md` and `phase-4-design.md`), so a bare
`design` could not say which one it meant. The forward direction never is:
at most one file is stored under the bare stem `design`.

## Reserved identifiers

- `roadmap`, and `phase-<n>-roadmap`, never name a phase: `roadmap.md` is
  the roadmap's own document.
- A new phase's slug is refused (`rdm_ext_roadmaps::ops::phase::validate_new_phase_slug`,
  for `phase create`, `phase split`, `promote` and `promote --into`) when:
  - it is not a single path segment (it holds a `/` or a `\`), so its file
    would not be `<slug>.md` directly in the roadmap's directory;
  - it is `roadmap`;
  - it is a number, which would name the phase holding that number, not
    the file;
  - it is spelled `phase-<n>-<rest>`, which would capture identifiers that
    already name a bare `<rest>` phase (drop the prefix: the number is the
    `phase:` field);
  - an existing legacy `phase-<n>-<slug>` phase of the roadmap already
    claims it, which the new bare file would shadow.

## No migration

Phase files created before bare stems keep their `phase-<n>-<slug>.md`
names forever. There is no rename command and no migration: renaming a file
would break every link, review target and run record spelled with the old
stem, and the legacy alias already lets a new-style identifier find a new
file. A roadmap holding both kinds of file is fully supported.

## Which references are stable

Only a **stem-spelled** reference is stable across a reorganization. A
number-spelled one (`rdm:phase/r/3`, `rdm phase show 3`) names whichever
phase holds that number at the time it is read, so after a renumber it may
name another phase. The references rdm itself writes are stem-spelled: the
roadmap's `phases` list and review targets. Prefer stems in links you write
by hand.

## Reorganizing a roadmap

Three operations reorder phases, all through one helper
(`rdm_ext_roadmaps::ops::reorder::apply_numbering`) that rewrites only
`phase:` fields and the roadmap's `phases` list and never deletes or
renames a file:

| Command | Numbering |
|---|---|
| `rdm phase renumber <stem> --to <n>` / `--order <stem>…` | `1..=N` in the new order, closing any gap or duplicate number |
| `rdm phase split <stem> --slug <new> …` | `1..=N+1` with the new phase right after (or, `--before`, ahead of) the source |
| `rdm phase create <slug> --number <n>` on an occupied `n` | the new phase takes `n`; every phase numbered `n` or higher moves up one; the ones below are not rewritten |

The current order is always the phase files sorted by `phase:`, never the
possibly stale `phases` list. After a reorganizing write the `phases` list
mirrors the phase files in number order; an entry naming no phase file is
dropped, since it named nothing. Every refusal (an order that leaves out,
repeats or invents a stem; a position out of range; splitting a `done` or
`wont-fix` phase; a refused slug) is decided before the first write, so a
refused command changes nothing.

## Non-goal: moving between roadmaps

A phase's identifier includes its roadmap (`phase/<roadmap>/<stem>`).
`rdm roadmap split` moves phases to a new roadmap under their own stems;
the phases that stay are renumbered in place, but a reference to a moved
phase must name the new roadmap and is not rewritten. Reorganizing within
a roadmap never has that cost; moving a phase between roadmaps always
does.
