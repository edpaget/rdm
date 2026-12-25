# Roadmap file

`projects/<project>/roadmaps/<roadmap>/roadmap.md` holds a roadmap: a piece of work in ordered phases. `rdm roadmap create <roadmap>` writes it. Its body is free text.

## Example

```markdown projects/demo/roadmaps/accounts/roadmap.md
---
project: demo
roadmap: accounts
title: Customer accounts
phases:
- rdm:phase/accounts/schema
- rdm:phase/accounts/sign-up
dependencies:
- rdm:roadmap/auth
priority: high
tags:
- customers
---

Customers can create an account and see their orders.
```

```console
$ rdm roadmap show accounts
# Customer accounts
Project: demo
Slug: accounts
Priority: high
Tags: customers
Dependencies: auth
No phases yet.
Customers can create an account and see their orders.
```

It shows no phases, because the files of the two do not exist.

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `project` | Yes | Text | The slug of the project |
| `roadmap` | Yes | Text | The slug of the roadmap, which is the name of its directory |
| `title` | Yes | Text | The title people read |
| `phases` | Yes, also when empty: `[]` | A list of [references](reference-fields.md) | The phases, in order |
| `dependencies` | No | A list of [references](reference-fields.md) | The roadmaps to finish before this one |
| `priority` | No | `low`, `medium`, `high`, `critical` | How important it is |
| `tags` | No | A list of text | Its [tags](tags.md) |

A roadmap has no status. Its progress is counted from its phases.

## What rdm maintains

**`phases` mirrors the phase files.** The phases of a roadmap are the files beside it, in the order of their [numbers](phase-identity.md#identity-and-order). Creating a phase adds its link to the list, and removing the phase takes it out. [Reordering](phase-identity.md#reordering) writes the list again in the order of the numbers, with every file and without the entries that name none. A file made by hand is not in the list until then. That matters to one command: `rdm roadmap split` [goes by the list](phase-identity.md#splitting-a-roadmap), and not by the files.

**`dependencies` is changed by `rdm roadmap depend` and `undepend`.** `depend` refuses a roadmap that does not exist and a dependency that would close a circle. [Archiving](layout.md#archived-roadmaps) or deleting a roadmap takes it out of the lists of the others.

```console
$ rdm roadmap depend auth --on accounts
error: cyclic dependency: adding auth → accounts would create a cycle
# exit 1
$ rdm roadmap depend auth --on payments
error: roadmap not found: payments — create it with `rdm roadmap create`
# exit 1
```
