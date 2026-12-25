# Values

These are the forms of the values that several messages have in common.

## A document and its name

A document is named `<kind>/<id>`, such as `task/fix-login` or `phase/auth/design`. The id of a phase has a `/` of its own, so split at the first one only.

The document itself is always its whole text: the frontmatter between two lines of `---`, and the markdown after it. rdm does not parse it for you, and each entry of the frontmatter keeps the spelling that it has in the file, but for [a comment after it](../plan-data/undeclared-keys.md). [Plan data](../plan-data/README.md) has what the files of each kind contain.

## An edge

An edge is one [link](../plan-data/links.md) of a document, or one entry of a [field that names documents](../plan-data/reference-fields.md).

| Member | Value |
|---|---|
| `source` | The document that has the link |
| `target` | An object with one of the members below |
| `rel` | The relation: `links-to` for a link in a text, and for a field its own, such as `contains`, `depends-on` or `implements` |
| `locator` | Where the link is written |

`target` has one of these:

| Member | The link names | Value |
|---|---|---|
| `doc` | A document | Its name. It may not exist |
| `part` | A comment of a review | `doc`, `number`, and `fragment`, such as `c2` |
| `code` | A file or directory of the source repository | `path`, and if the link has them `rev`, `lines` with `start` and perhaps `end`, or `heading` |
| `commit` | A commit of it | `rev` |

`locator` has `in`, and depending on it:

| `in` | Other members |
|---|---|
| `body` | `start` and `end`: places in the body, counted in bytes |
| `part` | `part`, the position of the comment counted from 0, and `start` and `end` in its text |
| `field` | `path`, such as `phases[0]`, and `segments`, the same as a list: `["phases", 0]` |

The operation [`edge.list`](kernel-operations.md#edgelist) prints edges a little differently.

## The kinds

`host/kinds` answers with `kinds`, a list in the order of registration, and `reserved`, names that no kind can have. A kind has:

| Member | Value |
|---|---|
| `name` | Such as `phase` |
| `id` | The form of its ids: `{roadmap}/{stem}` |
| `layouts` | Where its files are, each with a `name` and a path as `template`. A roadmap and a phase have `active` and `archive`, the others only `active` |
| `roles` | Which field is the `title`, which the `status`, and which `commit` stamps it. `statuses` has the values with the `stage` that each stands for, and `searchable` says whether `rdm search` finds it |
| `references` | The fields that name documents, each with `field` and `rel` |
| `aliases` | Other ways to write the id in a link, such as the number of a phase |
| `parts` | Set for a kind with numbered parts, as the comments of a review |
| `contributed` | The [fields that extensions add](contributed-fields.md), each with `extension` and `field`, and `rel` if it holds links |

A member that would be empty can be missing. The `stage` lets an extension treat documents alike whose statuses have other names: `open` and `not-started` are both `pending`.

## Repositories and files

What is at a path of the source repository:

| `entry` | Meaning |
|---|---|
| `blob` | A file. Its content is in `base64`. For a symbolic link it is the path that the link has |
| `tree` | A directory |
| `gitlink` | A submodule |
| `path-missing` | There is nothing |
| `rev-missing` | The revision does not exist |

The files below a directory:

| `listing` | Meaning |
|---|---|
| `files` | `files` has a list of `path`, `kind` and `id` |
| `not-a-directory`, `path-missing`, `rev-missing` | Why there is none |

`path` begins at the root of the repository, also when a directory was asked for. `kind` is `file`, `symlink` or `gitlink`. Two files with the same `id` have the same content. The `id` can be missing.

A commit has `sha`, `committed_at`, a date with a time, and `summary`, the first line of its message.

## A result that can fail

Where rdm looked for something before the call and can say why it is not there, the result is an object with one member: `ok` with the value, or `err` with the reason as a text. `null` means that rdm did not look for it.
