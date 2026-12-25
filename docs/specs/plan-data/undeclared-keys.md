# Undeclared keys

A frontmatter key that rdm does not know, such as the note of another tool, is kept through every write, in any kind of document. rdm does not interpret its value, except that an `rdm:` link there counts as a [backlink](backlinks.md#documents), but not in `project.md`.

## What is kept

The text of the entry is written back as it was found, with its spelling, quotes, style and the comments inside it. `1.10` stays `1.10`, and `0123456` stays `0123456`. A comment after the last value of the entry is lost: `a: 1  # why` becomes `a: 1`.

```markdown projects/demo/tasks/fix-parser.md
---
owner_tool: 1.10
project: demo
title: Fix the parser
status: open
priority: high
created: 2026-03-14
external:
  ticket: 0123456   # in the old tracker
  labels: [parser, yes]
---
```

```console
$ rdm task update fix-parser --status in-progress --no-edit
Updated task 'fix-parser' → status: in-progress, priority: high
$ cat plans/projects/demo/tasks/fix-parser.md
---
project: demo
title: Fix the parser
status: in-progress
priority: high
created: 2026-03-14
owner_tool: 1.10
external:
  ticket: 0123456   # in the old tracker
  labels: [parser, yes]
---
```

Line ends are written as line feeds. When the whole frontmatter was indented, the entry moves to the first column.

## Where it goes

**At the top level,** after rdm's own fields, in the order the file had them. The first write moves a key that was between them; the next one changes nothing.

**Inside a field of rdm's,** after the keys rdm writes there. This holds for:

- the `gate_override` of a phase or task, and the `source` of a project;
- the `target` and `guidance` of a review;
- a review comment, its `doc` and its `anchor`;
- a unit of a run, and each of its rounds.

Such a key belongs to the mapping it is in. When that one is removed or replaced, the key goes too: clearing an override also removes what another tool wrote in it.

## Aliases

rdm writes its own fields without YAML anchors. So an unknown key whose value is an alias of an anchor on one of rdm's fields cannot be kept. rdm refuses to write that file. Write the value out, or put the anchor on a key rdm does not know.

## Promoting a task

`rdm promote --roadmap-slug` replaces the task with a roadmap, and its unknown keys move to the first phase. A key that a phase knows, such as `difficulty`, is dropped. `rdm promote --into` keeps the task, and the keys stay with it.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `failed to parse frontmatter: cannot rewrite: unknown key … refers to anchor … on a key rdm rewrites; inline the value or move the anchor` | The alias described above, also of a dropped key when a task is promoted. Nothing is written | 1 |
