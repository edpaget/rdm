# Tour output

A [tour](tours.md) is printed as text, or as JSON with `--format json`, and `rdm serve` shows it as a page. All three show the same tour. Text and page show control characters except tabs, and those that change the direction of text, as an escape such as `\u{1b}`. JSON has them as they are. For warnings and refusals the [rule of `rdm citation`](citation-lookup.md#commands) holds.

## Text

`--format human` and `--format table` print the same text. `--format markdown` prints markdown, with the changed lines as code blocks.

A changed line has its number, after `-` for a removed and `+` for an added one. [Tour contents](tour-contents.md) says what else is there.

## JSON

```console
$ rdm tour --head fix-limit --format json
{
  "base": "<sha>",
  "documents": "docs/**/*.md",
  "head": "<sha>",
  "links_note": null,
  "not_explained": {
    "broken": [],
    "code": [],
    "file_citations": [],
    "more_broken": [],
    "more_sections": [],
    "not_analysed": [],
    "partly_parsed": [],
    "sections": [],
    "skipped": [],
    "unread": [],
    "whole_files": []
  },
  "note": null,
  "omitted": {
    "documents": 0,
    "files": 0,
    "lines": 0,
    "sections": 0,
    "undiffed": [],
    "unlisted": []
  },
  "stops": [
    {
      "code": [
        {
          "at_head": "there",
          "changes": [
            {
              "end": 7,
              "item": null,
              "no_newline": false,
              "side": "base",
              "start": 7,
              "text": "        self.failures > 5\n"
            },
            {
              "end": 7,
              "item": null,
              "no_newline": false,
              "side": "head",
              "start": 7,
              "text": "        self.failures >= 5\n"
            }
          ],
          "citations": [
            {
              "line": 4,
              "text": "Checked before the password, so the answer does not depend on it."
            }
          ],
          "covers": {
            "kind": "function",
            "lines": {
              "end": 8,
              "start": 4
            },
            "name": "Login::refuse"
          },
          "narrower_lines": 0,
          "path": "src/login.rs",
          "shown_at": null,
          "side": "head"
        }
      ],
      "document": "docs/login.md",
      "heading": "refuse-a-locked-account",
      "lines": {
        "end": 6,
        "start": 3
      },
      "linked_from": [],
      "status": "unchanged",
      "subsections": [],
      "text": [
        {
          "end": 6,
          "start": 3,
          "text": "## Refuse a locked account\n\nA locked account cannot log in, whatever the password.\n\n"
        }
      ],
      "text_changes": [],
      "title": "Refuse a locked account"
    }
  ]
}
```

Every key is always there. Lines count from 1.

| Key | Holds |
|---|---|
| `note` | What to know of the range, or `null` |
| `links_note` | Why the plan documents could not be read. `linked_from` is then `null` at every stop |

### A stop

| Key | Holds |
|---|---|
| `heading`, `title` | Both `null` for the text above the first heading. `heading` is `""` when a heading has nothing a link could name. In a document that was not read, `heading` is what the code cites, and `title` is `null` |
| `status` | The [state of the text](tour-contents.md#the-stops) |
| `lines` | The first and the last line of the section's own text. Both are 0 in a document that was not read |
| `text` | The lines of that text that did not change, as a list of pieces of consecutive lines, each with `start`, `end` and `text`. It is `[]` when every line changed, and `null` when there was no room or the document was not read |
| `subsections` | `heading` and `title` of the sections directly beneath it |
| `text_changes` | The changed runs of the text. It is `null` when there was no room to say where, or the document was not read, and `[]` when the state is `unknown` |
| `code` | The items that cite the section |
| `code.side` | The side that the name and the lines of the item are from: `head`, or `base` when the head is not known to have it |
| `code.at_head` | `there`, `gone`, or `unknown` when the file at the head was not analysed, or only in part |
| `code.covers` | As in [`rdm citation`](citation-lookup.md#json) |
| `code.citations` | The `line` and the `text` of each citation of the section in this item |
| `code.shown_at` | `document` and `heading` of the stop that has the changes, when it is not this one |
| `code.narrower_lines` | How many changed lines are at the stop of a nearer citation |
| `linked_from` | The plan documents that link to the section: one entry for each document and part. `part` is the number of the part, such as a comment of a review, or `null` for links outside one. `links` has each link once, as it is written |

The pieces of `text`, with the runs of `text_changes` that are from the side of the section, are the whole text: a changed line is in its run and not in `text`. That side is `base` for a removed section, and else `head`. Where `text_changes` does not say what changed, because it is `null` for want of room or the state is `unknown`, `text` has every line.

### A run of lines

`changes` and `text_changes` hold runs of consecutive lines of one side.

| Key | Holds |
|---|---|
| `side` | `base` for removed lines, `head` for added ones |
| `start`, `end` | The first and the last line |
| `text` | The lines with their line feeds, or `null` when there was no room |
| `no_newline` | Whether the run has the last line of the file, and that has no line feed |
| `item` | What the lines are in, when only a citation of the whole file explains them. It is `null` between items, and when the run has no text |

### What is not explained

| Key | Each entry has |
|---|---|
| `code` | `path`, and `items` with `item`, `side` and `changes`. `item` is as `covers`, or `null` between items. An added or deleted file has one item, of the kind `file`, with its path as the `name` and all its `lines`, also those that a citation explains. Its `side` is `head` when it was added |
| `not_analysed` | `path`, `reason`, the number of changed `lines`, and `changes`. These never have a text, and there are none when there was no room for their numbers. The reason is `symlink`, `markdown`, `too-many-changes`, `too-many-headings`, or [one of `rdm citation`](citations.md#which-files-are-read). A file with two different reasons has an entry for each, and files whose names read the same have one each |
| `whole_files` | `path`, `change`, `from`, `base` and `head`. `change` is `moved`, `binary`, `submodule`, `empty`, or `unknown` when it cannot be compared. `from` is the old path of a moved file. `base` and `head` are git objects |
| `broken` | The citation as `rdm citation` prints it, and in `by_this_range` whether this change broke it. That is `null` when the document at the base was not read |
| `more_broken` | `path`, and the `lines` of citations there was no room for. `rdm citation from <path> --at <head>` shows them |
| `unread` | A cited `document` that was not read, the `reason`, which is `too-large` or `too-many-headings`, and the number of `citations` that the head has of it |
| `sections` | `document`, `heading`, `title`, the `citations` with `path`, `line` and `covers`, and the number of `more_citations` |
| `more_sections` | `document`, and the `headings` there was no room for. `rdm citation to <document> --at <head>` shows what cites them |
| `file_citations` | `path`, the number of `lines`, and the `sections` |
| `partly_parsed`, `skipped` | As `partly_parsed` and `not_analysed` of `rdm citation` |

In `code`, and in the `item` of a run, the name of an item longer than 200 characters is cut, and begins with `…`. Paths, and the names in `covers`, are whole.

### What was left out

| Key of `omitted` | Holds |
|---|---|
| `files` | How many files have the reason `too-many-changes` |
| `lines`, `sections` | How many are without their text. The lines of files not analysed do not count |
| `documents` | How many documents, changed or cited, were not read because there was no room for their headings |
| `undiffed` | The files that the [comparing](tour-bounds.md#comparing) did not reach |
| `unlisted` | An entry for each list that ends before its last name |

The entries of `unlisted` are in the order that the first row names the lists in. Each has these keys:

| Key | Holds |
|---|---|
| `list` | The key of the list: `not_analysed`, `whole_files`, `more_broken`, `unread`, `more_sections`, `partly_parsed`, `skipped` or `undiffed` |
| `count` | How many are missing |
| `first`, `last` | The first and the last of them. A long one is cut, and begins with `…` |
| `lines` | How many changed lines the files missing from `not_analysed` have. It is 0 for every other list |
| `reason` | `too-many-headings` for the documents that are missing from `not_analysed` for this reason. It is `null` for its other files, and for every other list |

So `not_analysed` can have two entries. The one with `null` comes first. [Names](tour-bounds.md#names) says why they are apart.

| `list` | `count` counts | `first` and `last` are |
|---|---|---|
| `more_broken` | Lines with a broken citation, each once | `<path>:<line>` |
| `more_sections` | Sections | `<document>#<heading>`, or the document for the text above its first heading |
| `skipped` | Files | An extension, such as `.py`, or `no extension` |
| The others | Files, each once | A path |

Extensions can call the same as the operation `tour.show`.

## The page

The server shows a tour at [an address of its own](../server/tour.md#route), where the two revisions are entered in a form. Line numbers, citations and sections link to what [annotates them](code-annotations.md).

The page does not take a phase or a task, because a server knows no worktrees. `rdm review source --on <item>` prints the two revisions to enter.

## Errors

The command prints the message and exits with 1. An extension that calls the operation gets the code. The errors of [`rdm citation`](citation-lookup.md#errors) about the project, its source repository, a revision and the documents apply too.

| Code | Message | Cause |
|---|---|---|
| `citations.no-default-branch` | `` the source's default branch `<branch>` … is not in … `` | There is no `--base`, and the source repository does not have the branch. Set another with `rdm project update <project> --source-branch <branch>` |
| `citations.no-common-base` | `` no commit to start from is both in `<head>` and in … `` | There is no `--base`, and the head shares no commit with the default branch |
| `citations.no-review-source` | `` the range `<item>` is reviewed at cannot be found … `` | `--on` where worktrees cannot be read, such as over HTTP |

A refusal of `rdm review source --on`, such as that the item has no worktree, comes under its own code. `--on` together with `--base` or `--head` exits with 2.
