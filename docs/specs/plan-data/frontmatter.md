# Frontmatter

Each document begins with frontmatter: YAML between two lines `---`. A markdown body follows. rdm reads any YAML style, and writes one.

```markdown
---
project: demo
title: "Fix: the parser"
status: wont-fix
priority: high
created: 2026-03-14
tags:
- parser
- yes
close_reason: |
  Superseded by the roadmap.
  See `parser-rewrite`.

---

The body starts here.
```

## Reading

- **A required field needs a value.** `title:`, `title: null` and `title: ~` are errors. An empty title is `title: ""`.
- **An optional field may be empty.** It then counts as absent.
- **A text field takes any scalar without a YAML tag.** `title: 0755` is the text `0755`, and `yes` is the text `yes`. `title: !!int 5` is an error.
- **YAML tags are best left out.** One on an empty optional field is an error, such as `completed: !later`. One that is a value of the field is read as that value: `priority: !high` is `high`.
- **A byte order mark** at the start of the file is an error.
- **Fields may come in any order.**

## Writing

rdm writes its own fields in a fixed order, then the [keys it does not know](undeclared-keys.md).

- Each field is on a line of its own, whatever its length. A nested mapping is indented by two spaces.
- The items of a list are at the column of their key. An empty list is `[]`.
- An optional field without a value is left out.
- Comments between fields are dropped.

The body is kept as it is. rdm puts one empty line between the closing `---` and the body, and adds it to a file without one. A file with CRLF line ends gets one more, at the first write only.

## Strings

| A string | Is written |
|---|---|
| That can be read as nothing else, such as `Fix the parser` | Bare |
| That YAML would read as something else, such as `fix: it`, `true`, `null`, `0755`, `1_000`, an empty one or one that ends in a space | In double quotes, with `"` and `\` escaped by `\` |
| That is a date, a time, `yes`, `no`, `on` or `off` | Bare. Another YAML tool may read it as something else than text |
| That is a single `-`, `#` or `.` | In single quotes, which are used for nothing else |
| With a tab, U+2028 or U+2029, on one line | In double quotes, with `\t`, `\L` or `\P` |
| Of several lines | As a block: `\|` when it ends in one line feed, `\|-` when in none, `\|+` when in several |
| Of several lines, with a character a block cannot hold, such as a carriage return | On one line in double quotes, with escapes such as `\n` |

A block whose first line begins with a space has a digit after the `|`, which says how far it is indented: `|2-`. The lines of a block are written as they are, spaces at their end included, so an editor that removes those changes the value.

**The empty line before the closing `---`.** When the last field is a block that ends in a line feed, as `close_reason` above, rdm leaves an empty line after it. Without that line the value is read without its last line feed.

## Rewriting an older file

A file in another style keeps its meaning. rdm changes the style the next time it writes the file, and never writes one only for that. The write after it shows no difference in style.

## Refusals

Each stops the command, with exit status 1. Only `rdm search` passes over a task, roadmap or phase. It then exits with 0 and says nothing, but finds no tasks when one task cannot be read, no roadmaps or phases when one roadmap cannot, and none of a roadmap's phases when one of them cannot. A review that cannot be read does stop a search that covers reviews, as each one does without `--type`, `--status` and `--tag`.

| Message | Cause |
|---|---|
| `failed to parse frontmatter in <path>: … at line <n>, column <n>` | The YAML is not valid, a required field is missing, or a value is not one the field can have |
| `failed to parse frontmatter in <path>: duplicate field …` | A field is there twice. No position is given |
| `document is missing frontmatter delimiters (---)` | One of the two `---` lines is not there. The file is not named |
