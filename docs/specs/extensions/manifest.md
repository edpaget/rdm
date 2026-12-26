# Manifest

The manifest is what an extension says of itself: its name, its versions, and what it offers. rdm asks for it with [`initialize`](messages.md#initialize), before anything else, and may [keep it](protocol.md#the-manifest-cache). So it has to be the same each time.

## Fields

| Field | Required | Value |
|---|---|---|
| `name` | Yes | The name of the extension, such as `acme` or `acme-tools`: lowercase letters and digits, starting with a letter, with single hyphens between parts. It is the name that the program is [trusted](trust.md#trusting-one) as |
| `version` | Yes | The version of the extension, a semantic version such as `1.0.0` |
| `api` | Yes | The [versions of the API](#api-versions) that it works with, such as `^0.1.7` |
| `requires` | No | Extensions that it needs: an object of names and version ranges, such as `{"tasks": "^0.25"}`. See [registration](registration.md#requirements) |
| `operations` | No | A list of [operations](#an-operation) |
| `subscriptions` | No | A list of [subscriptions](#a-subscription) to events |
| `fields` | No | Fields that it adds to documents. See [contributed fields](contributed-fields.md#declaring-a-field) |
| `routes` | No | Addresses that it answers on the server. See [routes](routes.md#declaring-a-route) |
| `assets` | No | Files that the server sends. See [files](routes.md#files) |
| `slots` | No | Parts of pages that it fills. See [slots](pages.md#slots) |

A field with another name is ignored, so a misspelled one has no effect and gives no message. The same holds inside the parts.

## An operation

| Field | Required | Value |
|---|---|---|
| `name` | Yes | [A group and a verb](operations.md#names), such as `acme.words` |
| `summary` | Yes | One line, which the help of its command shows |
| `input` | Yes | The [schema](schemas.md) of the input |
| `output` | Yes | The schema of the output |
| `mutates` | No | `true` if the operation may change plan data. `false` when it is left out |
| `hints` | No | What its command looks like. See [command hints](command-hints.md) |
| `renders` | No | Formats in which the extension [writes the output itself](output.md#its-own-text): `human`, `table`, `markdown` |
| `view` | No | `true` if the extension [describes the output in blocks](output.md#blocks) |

## A subscription

| Field | Required | Value |
|---|---|---|
| `event` | Yes | `pre-write`, `validate`, `post-write` or `post-commit`. See [events](events.md#the-four-events) |
| `kinds` | Yes | The kinds of document that it is told about, such as `["task", "phase"]`. At least one, and there is no wildcard |
| `detail` | No | `refs` for which documents changed, or `full` for their text too. `refs` when it is left out |

There is one subscription for each event, with all its kinds.

## API versions

The contract of these pages has a version of its own, apart from the version of rdm. This is `0.1.16`. An extension names in `api` what it works with, and an rdm outside that range [refuses](registration.md#refusals) it. rdm also sends its version with `initialize`.

Ask for the version that added the newest thing that you use. An older rdm would otherwise take the extension and ignore the part that it does not know. `^0.1.7` stands for `0.1.7` and every later version that begins with `0.1`. The same sign before a version from `1.0` on allows all with the same first number.

What is not in this table was there before `0.1.1`:

| Version | Added |
|---|---|
| `0.1.1` | `renders`, and the message [`op/render`](messages.md#oprender) |
| `0.1.2` | [Warnings](operations.md#warnings) |
| `0.1.3` | In the [kinds](values.md#the-kinds): what a part is called, which entry holds a commit, and how reference fields take part in backlinks |
| `0.1.4` | In the kinds: a second form of alias, `numbered-prefix` |
| `0.1.5` | [Links to a part of a document](values.md#an-edge), such as a comment of a review |
| `0.1.6` | In the kinds: the statuses that a kind declares |
| `0.1.7` | `view` and [`op/view`](messages.md#opview), and all hints but `positional`, `env` and `body` |
| `0.1.8` | `routes` and `assets` |
| `0.1.9` | [Listing files](repository-requests.md#the-source-repository) of a source repository |
| `0.1.10` | `fields` |
| `0.1.11` | `slots`, the title of a route, and asking for [parts of a page](document-requests.md#fragments-of-a-page) |
| `0.1.12` | [Last changes](document-requests.md#last-changes) |
| `0.1.13` | The error class `upstream` |
| `0.1.14` | Links to a heading of a source file |
| `0.1.15` | Ids of listed files, reading a file by its id, and whether a branch or tag leads to a commit |
| `0.1.16` | [What the commits before a revision changed](repository-requests.md#the-commits-before-a-revision) |

A program that reads edges or kinds should ignore members that it does not know, and pass over a target or an alias whose form is new to it. Later versions add more of them.

A manifest that cannot be used is refused as a whole: see [registration](registration.md#refusals).
