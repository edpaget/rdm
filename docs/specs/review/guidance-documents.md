# Guidance documents

A guidance document is a markdown file in which a project tells the people and agents that plan, implement and review its work what to follow: its architecture, its practices, and facts to accept. The files are in the project's source repository, at `docs/guidance/*.md` unless [configured otherwise](#where-documents-are). `rdm agent-config --guidance --project <project> --out <directory>` [writes the first two](#starting-a-projects-guidance), and [`rdm guidance`](guidance-selection.md) picks out those that apply.

## Example

```markdown docs/guidance/structure.md
---
title: Structure
kind: architecture
stages: [plan, review]
scope: ["src/", "**/*.sql"]
reviewers: [architecture, architectural-fit]
---

### DATA-1 — Only the store writes to the database

Every other module goes through it, so that a table can change in one place.
```

```console
$ rdm guidance list --stage plan
Revision: <sha>
Path                        Kind                   Stages                   Scope           Reviewers                        Anchors
docs/guidance/structure.md  architecture           plan, review             src/, **/*.sql  architecture, architectural-fit  DATA-1
docs/guidance/trust.md      premise (trust model)  plan, implement, review  all             all                              TRUST-1
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `title` | Yes | Text | The title |
| `kind` | Yes | `architecture`, `practice`, `premise` | A rule about the structure of the system, a rule about how work is done, or a fact the reader accepts |
| `stages` | Yes | A list of `plan`, `implement`, `review` | When it applies |
| `scope` | No | A list of [patterns](#scopes) | The source paths it applies to. Without it, the whole repository |
| `reviewers` | No | A list of [reviewers](#reviewers) | Who reads it at a review. Without it, `architecture` and `architectural-fit` for the kinds `architecture` and `practice`, and everyone for a `premise` |
| `trust_model` | No | `true`, `false` | `true` for the document that is the project's [trust model](#trust-model). Without it, `false` |

An unknown key is ignored with a warning.

### Reviewers

| Review of | Reviewers |
|---|---|
| Code | `ac`, `correctness`, `tests`, `architecture`, `api-docs`, `changelog`, `security` |
| A plan | `scope`, `specification`, `acceptance-criteria`, `intent-alignment`, `code-change`, `confirmation`, `architectural-fit` |

What a review does with a broken rule is in [the kinds of a finding](../lane/finding.md#kinds), and with a premise that speaks against a finding in [premises](../lane/verdicts.md#premises).

## Trust model

A trust model says whom the project trusts and whom it does not. Without one nobody can say which attacker counts, so **a project's security is reviewed only when a document has `trust_model: true`.** The title and the anchors of the document do not matter, and a premise without the key is none.

```markdown
---
title: Threat model
kind: premise
trust_model: true
stages: [plan, implement, review]
---

### TRUST-1 — Contributors are trusted

Everyone who can push to this repository is trusted. Text from anybody else is not.
```

The document has to reach every reviewer. Therefore it is a `premise`, is for the stages `plan` and `review`, and has neither `scope` nor `reviewers`. Several documents can be marked.

| | With a trust model | Without one |
|---|---|---|
| The reviewer `security` | Runs when it is [chosen](../lane/reviewers.md#choosing-them) | Never runs |
| A [finding](../lane/finding.md) that depends on an attacker | Is judged like any other | Is recorded, and [holds nothing back](../lane/verdicts.md#without-a-trust-model) |
| The review | | Says that security was not reviewed, and what changes that |

A review of a change goes by the documents at the base of the change. One that adds the trust model is therefore still reviewed without it. So is a branch that is older than the mark: rebase it first, or its security is not reviewed.

## Anchors

A heading of the form `### <ID> — <title>` names a rule, so that a review can cite it. The ID is one or more upper-case words and a number, joined by `-`, such as `TDD-1` or `API-DOCS-12`. The number has no leading zero. An em dash with a space on each side comes before the title.

An ID names one rule of the project, whichever document it is in. A heading that looks like an anchor and is none, such as `### TDD-1: Title`, `### tdd-1 — Title` or `## TDD-1 — Title`, gives a warning. Headings in a code block do not count.

## Scopes

A pattern is compared with the whole path from the root of the repository, and upper and lower case differ. Names that begin with `.` are matched like others.

| Pattern | Matches |
|---|---|
| `src/*.rs` | The `.rs` files directly in `src`. `*` and `?` do not match `/` |
| `src/**`, `src/` | Everything in `src`, at any depth |
| `**/*.md` | Every `.md` file |
| `src/[ab].rs` | `src/a.rs` and `src/b.rs` |
| `{src,docs}/**` | Everything in either directory |
| `src/login.rs` | That file |

`src` without a slash does not match the files in the directory `src`. rdm warns when a pattern names a directory in this way.

## Where documents are

The key [`guidance.documents`](../plan-data/configuration.md#keys) is one pattern from the root of the source repository. `rdm config set guidance.documents "rules/**/*.md" --project <project>` sets it for one project.

Every file the pattern matches has to be a guidance document, whichever documents a command asks for: one invalid file fails them all. A symbolic link is followed to a file in the repository.

## Starting a project's guidance

`rdm agent-config --guidance` writes two documents to edit and commit, in the directory of `guidance.documents` beneath `--out`:

| File | Holds |
|---|---|
| `practices.md` | Two common practices, each with an anchor |
| `threat-model.md` | A premise that says who is trusted, marked as the [trust model](#trust-model) |

A file that exists is kept as it is.

```console
$ rdm agent-config --guidance --project demo --out code
Wrote code/docs/guidance/practices.md
Wrote code/docs/guidance/threat-model.md
$ rdm agent-config --guidance --project demo --out code
Kept code/docs/guidance/practices.md (already exists)
Kept code/docs/guidance/threat-model.md (already exists)
```

## Without guidance documents

When no file matches `guidance.documents`, rdm uses the first of `docs/principles.md`, `CLAUDE.md` and `AGENTS.md` that exists. It counts as a `practice` for every stage, path and reviewer, without anchors. The output says so. If there is none of them either, nothing applies, and that is no error.

So the first guidance document takes the place of those files, also when it is only a trust model. Rules that are in them have to be moved.

## Refusals

A document that breaks a rule of this page is invalid. The commands then list every problem after `the project's guidance is invalid:`, each with its file:

| Message | Cause | Exit |
|---|---|---|
| ``has no frontmatter …`` | The file does not begin with a `---` block | 1 |
| ``its frontmatter cannot be read: …`` | It is not YAML, or a field that takes a list has something else | 1 |
| ``is not UTF-8 text …`` | The file has another encoding, or is no text | 1 |
| `` `title` is missing or blank`` | There is no title. The same for `kind` | 1 |
| `` `stages` is missing …`` | There is no list of stages | 1 |
| `` `kind`: invalid kind: '<value>' …`` | There is no such kind. The same for a stage or a reviewer | 1 |
| `` `trust_model` is not a boolean …`` | It is something else than `true` or `false` | 1 |
| `` `trust_model: true` …`` | The document would [not reach every reviewer](#trust-model). The message says which field to change | 1 |
| ``… is an empty list, so the document would never apply …`` | `stages`, `scope` or `reviewers` is `[]` | 1 |
| `` `scope` pattern `<pattern>` …`` | The pattern is no glob, begins with `/` or `!`, or has an empty, `.` or `..` part | 1 |
| ``anchor `<ID>` is used more than once …`` | Two rules of the file have the same ID | 1 |
| ``anchor `<ID>` is already used in <file> …`` | A rule of another file has it | 1 |
| ``is a symlink that leads to no file …`` | The target is missing, or outside the repository | 1 |

`rdm agent-config --guidance` has refusals of its own:

| Message | Cause | Exit |
|---|---|---|
| `--guidance requires --out` | It was not said where to write | 1 |
| ``… rdm cannot tell in which directory a new document would go …`` | `guidance.documents` names no one directory, such as `docs/*/rules.md` | 1 |
