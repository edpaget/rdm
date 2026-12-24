---
title: Spec pages
kind: practice
stages: [plan, implement, review]
scope: ["docs/specs/"]
---

[`DOC-7`](documentation.md#doc-7--a-spec-reads-as-an-abstract-interface) says what a spec holds. These rules say how its pages are laid out.

### DOC-8 — Every spec page has the same shape

- **The title is the capability.** One to three sentences follow: what it is, and what a caller can rely on.
- **The sections come in the order `DOC-7` names them,** and each heading names its subject.
- **How the capability fails comes last.** Its own error codes and refusals are a table of the message or code, its cause and the exit status.

#### Why

Who knows one page knows where to look on the next. A heading that names its subject is one that code can cite.

### DOC-9 — A file page shows an example, then every field

It opens with the path of the file and the command that creates it. `## Example` holds a whole file. `## Fields` is a table of `Field`, `Required`, `Values` and `Meaning`, with one row for each field. The name comes first. It and every value are in backticks.

#### Why

Someone who writes the file by hand copies the example, then looks up the fields to change.

### DOC-10 — Every example can be run

- **A `console` block holds commands and what they print.** A command starts with `$ `. `# exit 1` after its output gives the status of one that fails.
- **What is not shown is marked.** `…` stands for text left out, and `<sha>`, `<date>`, `<id>` and `<dir>` for what changes from run to run. Only the line that says a change is staged is left out unmarked.
- **An example file has its path in the info string** of its block: `markdown projects/demo/tasks/fix-login.md`.
- **The `README.md` of an area sets up its plan repo,** in one `sh setup` block. Each page starts from a fresh copy.
- **A command that is not meant to be run stays inline.**

#### Why

An example nobody has run is often wrong. One in this form can be run as it stands, and its output compared.
