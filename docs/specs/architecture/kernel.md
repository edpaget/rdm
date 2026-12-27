# The kernel

The crate `rdm-kernel` knows documents, links, tags, changesets and source repositories. It knows no task, status or review: each kind of document comes from the [extension](built-in-extensions.md) that owns it. The other parts of rdm read and write plan data through the kernel.

## Documents and kinds

A document is YAML frontmatter and a markdown body. The kernel keeps each top-level entry of the frontmatter as the text it was written in. So an entry that nobody changes is written back [as it was](../plan-data/undeclared-keys.md).

A built-in extension declares a kind of document with these parts:

| Part | Says |
|---|---|
| Name | What the kind is called in a link, such as `task` |
| Id | What identifies a document of the kind in its project, such as `{roadmap}/{stem}` for a phase |
| Layouts | Under which paths its documents are stored. A kind can have several, as roadmaps do for the [archive](../plan-data/layout.md#archived-roadmaps) |
| Aliases | What else an id can be written as, such as the number of a phase |
| Roles | Which entry is the title and which the status, which statuses there are, and whether search looks at the kind |
| Reference fields | Which entries name [other documents](../plan-data/reference-fields.md), and by which relation |
| Parts | Which entry holds a numbered list of parts, as a review has comments |
| Checks | What the owner checks when a document is read as its kind |

From these the kernel finds a document by its name, lists all of a kind, and tells which document a path is. Two extensions cannot declare the same kind.

`project.md` and `rdm.toml` are documents of no kind. A project is the scope that documents belong to.

## Links and edges

The kernel reads the [`rdm:` links](../plan-data/links.md) of a document. Each link is an edge: the document it is written in, what it names, a relation, and the place.

| The link stands in | Its relation |
|---|---|
| The body, or the text of a part | `links-to` |
| A reference field | The one that the field declares, such as `depends-on` |
| Another entry of the frontmatter | `refers-to` |

In a reference field, a bare name can count as a link too. Any other entry counts when its whole value is a link, at any depth, also when no extension declares it.

The kernel gives all edges of a project at once, or those that a filter selects. Following them from document to document, ordering them and finding cycles is left to extensions.

## Tags

The kernel reads and writes the [tags](../plan-data/tags.md) of a document of any kind, finds documents by them and counts them. No tag means anything to it.

## Changesets and sessions

What a command writes is recorded in the [changeset](../plan-data/changesets.md) of its [session](../plan-data/sessions.md). The kernel holds these records, and the locks that keep processes apart. [Storage](storage.md) says how a write gets there.

## The source repository

The kernel says what rdm can ask a project's source repository: to resolve a revision, to read a file or list a directory at it, to compare two revisions, and which worktrees there are. These questions only read. `rdm-git` answers them.

Two things do change the source repository, and go through `rdm-git` and not through the kernel: `rdm worktree`, as [Worktrees](../review/worktrees.md) says, and submitting a change review, which adds a ref that [keeps its commits](../review/change-reviews.md#kept-commits).

## What it leaves to extensions

- the kinds of document, their fields and their statuses;
- which changes of status are refused, and why;
- commands and web pages, and what they show;
- search, reports, and what follows from many links together.

How extensions are registered and called is not in the kernel either. That is the work of the [host](requests.md), and [Extensions](../extensions/README.md) has the contract.
