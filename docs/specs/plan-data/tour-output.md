# Tour output

A [tour](tours.md) is printed as text, or as JSON with `--format json`, and `rdm serve` shows it as a page. All three show the same tour. Text and page show control characters except tabs, and those that change the direction of text, as an escape such as `\u{1b}`. JSON has them as they are.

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
    "whole_files": []
  },
  "note": null,
  "omitted": {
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
      "text": "## Refuse a locked account\n\nA locked account cannot log in, whatever the password.\n\n",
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
| `heading`, `title` | Both `null` for the text above the first heading. `heading` is `""` when a heading has nothing a link could name |
| `status` | The [state of the text](tour-contents.md#the-stops) |
| `lines`, `text` | The section's own text, and its first and last line. `text` is `null` when there was no room |
| `subsections` | `heading` and `title` of the sections directly beneath it |
| `text_changes` | The changed runs of the text, or `null` when there was no room to say where |
| `code` | The items that cite the section |
| `code.side` | The side that the name and the lines of the item are from: `head`, or `base` when the head is not known to have it |
| `code.at_head` | `there`, `gone`, or `unknown` when the file at the head was not analysed, or only in part |
| `code.covers` | As in [`rdm citation`](citation-lookup.md#json) |
| `code.citations` | The `line` and the `text` of each citation of the section in this item |
| `code.shown_at` | `document` and `heading` of the stop that has the changes, when it is not this one |
| `code.narrower_lines` | How many changed lines are at the stop of a nearer citation |
| `linked_from` | The plan documents that link to the section, each with `document`, `link`, and in `part` the comment of a review that has the link, or `null` |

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
| `code` | `path`, and `items` with `item`, `side` and `changes`. `item` is as `covers`, or `null` between items |
| `not_analysed` | `path`, `reason`, the number of changed `lines`, and `changes` without their text. The reason is `symlink`, `markdown`, `too-many-changes`, or [one of `rdm citation`](citations.md#which-files-are-read) |
| `whole_files` | `path`, `change`, `from`, `base` and `head`. `change` is `moved`, `binary`, `submodule`, `empty`, or `unknown` when it cannot be compared. `from` is the old path of a moved file. `base` and `head` are git objects |
| `broken` | The citation as `rdm citation` prints it, and `by_this_range` |
| `more_broken` | `path`, and the `lines` of citations there was no room for. `rdm citation from <path> --at <head>` shows them |
| `sections` | `document`, `heading`, `title`, the `citations` with `path`, `line` and `covers`, and the number of `more_citations` |
| `more_sections` | `document`, and the `headings` there was no room for. `rdm citation to <document> --at <head>` shows what cites them |
| `file_citations` | `path`, the number of `lines`, and the `sections` |
| `partly_parsed`, `skipped` | As `partly_parsed` and `not_analysed` of `rdm citation` |

A name longer than 200 characters is cut, and begins with `…`.

### What was left out

| Key of `omitted` | Holds |
|---|---|
| `files` | How many files have the reason `too-many-changes` |
| `lines`, `sections` | How many are without their text |
| `undiffed` | The files that the [comparing](tour-bounds.md#comparing) did not reach |
| `unlisted` | Each [list that is cut](tour-bounds.md#lists-that-are-cut): its name in `list`, the `count` of missing files, and the `first` and `last` of them |

Extensions can call the same as the operation `tour.show`.

## The page

`GET /x/citations/projects/<project>/tour?base=<rev>&head=<rev>` shows the tour. The navigation of each project page links to it. Without a revision, the page is a form that asks for both. A field left empty stands for what the command takes without that option.

Line numbers, citations and sections link to what [annotates them](code-annotations.md). With `Accept: application/json` the answer is the JSON above, also without a revision.

The page does not take a phase or a task, because a server knows no worktrees. `rdm review source --on <item>` prints the two revisions to enter. Whoever [may read](../../rest-api.md#access-levels) from the server can see the source code shown.

## Errors

The command prints the message and exits with 1. An extension that calls the operation gets the code. The errors of [`rdm citation`](citation-lookup.md#errors) about the project, its source repository, a revision and the documents apply too.

| Code | Message | Cause |
|---|---|---|
| `citations.no-default-branch` | `` the source's default branch `<branch>` … is not in … `` | There is no `--base`, and the source repository does not have the branch. Set another with `rdm project update <project> --source-branch <branch>` |
| `citations.no-common-base` | `` no commit to start from is both in `<head>` and in … `` | There is no `--base`, and the head shares no commit with the default branch |
| `citations.no-review-source` | `` the range `<item>` is reviewed at cannot be found … `` | `--on` where worktrees cannot be read, such as over HTTP |

A refusal of `rdm review source --on`, such as that the item has no worktree, is passed on as it is. `--on` together with `--base` or `--head` exits with 2.
