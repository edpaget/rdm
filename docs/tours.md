# Tours of a change

`rdm tour` shows a change in the order of the documents that explain it. Each section that the changed code [cites](citations.md) is one stop: the section's text, the citation, and the changed lines it explains. Whatever no citation explains comes last, under its own heading. Every file whose content changed is there with the number of its changed lines. A file that moved, or changed [in another way than by lines](#which-changes-it-shows), is there by its name, and one of which only the mode changed is not shown. A very large change has [no room](#bounds) for everything. The detail gives way first: the text, where the lines are, and the links. A document over 1 MiB, or one for whose headings there is no room left, is not read, and is there by its name and the number of its changed lines. Names give way last, and a list that ends says how many it leaves out, with the first and the last of them.

```bash
rdm tour --project web                                     # what HEAD changed since it left the default branch
rdm tour --base v1.2.0 --head main --project web           # any range
rdm tour --on phase/auth/phase-1-design --project web      # the change of a phase or a task
```

The command changes nothing and exits 0 whatever it finds. It judges nothing either: a line without an explanation may need none.

`--format table` prints the same text as `human`. `--format markdown` prints the tour as markdown, with the changed lines as code blocks.

`rdm serve` shows the same tour as a page, `/x/citations/projects/<project>/tour`, which the navigation of every project page lists. See [The page](#the-page).

## Which range it shows

A tour compares two commits of the project's source repository, never the working tree.

- `--head` is the revision to show. It is `HEAD` when absent. Inside a worktree of the project that is the worktree's own `HEAD`.
- `--base` is the revision to compare it with, directly. When it is absent, it is the commit where the head left the source's default branch.
- `--on <phase|task>` takes both from the item's review source, as `rdm review source --on` prints them. It needs the item's worktree, and cannot be combined with the other two.

A revision you name has to be in the history of a branch, a remote-tracking branch, a tag or `HEAD`. Others are refused, such as a stash: over HTTP the same operation answers whoever may read from the server, and a stash is uncommitted work. To see the tour of one, create a branch at it. A server answers as if such a commit were not there, and takes fewer forms of revision than the command line: see [its policy](rest-api.md#policy).

A base that is not an ancestor of the head has changes of its own, and the tour shows those reversed. It says so in a note, and names the commit the two share: with that as `--base` they are gone.

## Which changes it shows

| Change | How it appears |
|---|---|
| Lines added or removed | Each line once: at a stop, or under what the tour cannot explain |
| A file added or deleted | All its lines, added or removed. Those of code that no citation explains are [one entry](#what-it-cannot-explain) |
| A file moved without an edit | One entry that names both paths, and no lines |
| A file moved and edited | All lines removed at the old path, all lines added at the new one |
| A binary file, a submodule, an empty file | One entry for the file, and no lines. A text that became binary, or was binary before, counts as a binary file |
| A file whose name is not UTF-8 | As above, but a text is [not analysed](#where-a-changed-line-goes): its lines are counted and nothing links to it, because the name shown is not its own. Files whose names read the same cannot be told apart. When several of them changed, all lines of each are counted; when one only took the name of another, nothing is shown |
| A file that became a symlink, or a symlink that became a file | A removal and an addition; the target of a symlink is its one line |
| A line feed at the end of the file, gained or lost | A change of the last line, with a remark on the side that has none |
| Only the mode, such as the executable bit | Not shown |

A line that moved is a line removed and a line added.

## Where a changed line goes

The head decides, and what is gone answers for itself. The first of these that applies:

1. **The file cannot be analysed**, for a reason `rdm citation` [gives too](citations.md#which-files-are-read), or because it is a symlink or a markdown file that is not one of the project's documents. The tour lists its path, the reason and the line numbers. The head and the base of a file are judged separately, but those of a document over 1 MiB, or without [room](#bounds) for its headings, together. A file whose changes there is no [room](#bounds) for is listed there too.
2. **The file is a document.** The line belongs to the innermost section around it. The text above the first heading is a section without a heading.
3. **The line was added.** It belongs to the innermost item around it that has a citation, and so to the section cited. The file is the outermost item. A comment, an attribute or an empty line in an item is a line like any other.
4. **The line was removed.** The items around it are asked in turn, from the innermost. An item that the head still has hands over to rule 3, so a citation the change removed explains nothing and one it added explains the old lines too. An item that is gone answers with its own citations: a deleted function is shown at the section it cited.
5. **No citation explains it.**

A [broken](citations.md#the-commands) citation explains nothing. An item is the same on both sides when it has the same kind and name. When a file has several of them, it is the one that holds the most unchanged lines of the other's code. Lines of its comments and attributes decide only between equals, and then the first in the file does. One that holds no unchanged line of the other is another item.

## The stops

A section is a stop when a citation of it covers changed code, or when its own text changed. Its own text ends at the next heading, so a change in a subsection makes a stop of the subsection alone. Documents are in path order and sections in the order of the document. A section the change removed follows the one that came before it.

A stop shows:

- the section's title and whether the range left it `unchanged`, or it was `changed`, `added` or `removed`. It is `unknown` when the document changed and the tour cannot say in which sections, such as a document that became binary. It is `not read` when neither side of the document was read, because one is over 1 MiB or there is no [room](#bounds) for the headings: then nobody knows whether the document has the section, and the stop has the citations and the code alone. In a document that moved every section is `added`, at the new path;
- its own text at the head, or at the base when it was removed: [whole, or the part around its changes](#the-text-of-a-section). The names of the sections beneath it are there too;
- each item citing it, with the text of the citations and the changed lines. Lines that only a citation of the whole file explains are under the item they are in, such as `in Landing::refuse:`, or `between items:`. `item not shown:` stands above those whose text there is no room for;
- the plan documents that link to the section with a [heading link](link-grammar.md#headings-of-a-markdown-file).

Code that the head no longer has is marked `gone at the head`. When the head's file was not analysed, or only in part, it may still have the code: then the tour says that it shows the code as the base has it.

An item that cites two sections has its changed lines at the first of the two stops. The other one says where they are. Lines in the item that have a nearer citation are at the stop of that one, and counted here.

An item's removed and added lines are together. Runs of nothing but empty lines of code are only named, as `(blank: +7, +12-13)`.

### The text of a section

A section whose text did not change is quoted whole, however long it is: it is there because it explains the code. One that was added or removed as a whole is quoted too, with a sentence that says so.

Of any other section with changed lines the tour shows the changed lines in their places, with up to three unchanged lines before and after each change. All lines have their numbers, those of the head, or of the base in a removed section and for a line with `-`. A sentence above them says how many unchanged lines were left out, and `…` stands where they were:

```text
33 unchanged lines of 1-40 left out:

      …
     17  A review names the commit it read.
     18
     19  Its branch may have moved since.
    -20  A review of another head is refused.
    +20  A review of another head is refused, unless it is waived.
     21  The refusal names both commits.
     22
     23  Nothing is written then.
      …
```

A section that has no more lines than that is there with all of them, and without the sentence. Only unchanged lines are left out, and the [JSON](#json) has them all.

When there is no [room](#bounds) to say which lines changed, the section is quoted whole with a sentence that says so, and its document is one of the files not analysed. A section whose text there is no room for has its changed lines alone, as far as those fit.

## What it cannot explain

The end of every tour has these lists, with `None.` under an empty one. Only the cited documents not read are absent when there are none. The line at the top counts the changed lines, and apart from them the files that changed as a whole and those that cannot be compared. The changed lines of files that their list has [no room](#bounds) to name are in the count, and it says how many files of the other two kinds are not listed.

| List | Holds |
|---|---|
| Changed code no citation covers | The lines of rule 5, by file and item, and those of an added or deleted file as one entry |
| Changed files not analysed | The files of rule 1, each with the reason and the number of its changed lines |
| Files changed as a whole | Files moved, changed binary files, submodules and empty files, and files that cannot be compared |
| Citations that name no section | Every broken citation at the head, and whether this change broke it, as far as that is known |
| Cited documents not read | The documents cited at the head, changed or not, that are over 1 MiB or have no room for their headings. Each has the number of its citations, which were not looked up: any may be broken |
| Sections changed without the code citing them | Where the text changed and the code may have to follow, or nothing cites it |
| Covered only by a citation of the whole file | Files with lines that only a citation of the file as a whole explains, which may say little of them |
| Files read in part | Changed or citing files with a syntax error; what is there may be missing or in the wrong place |
| Files not searched for citations | The files of the head, counted by reason and extension |

An added file is one entry with all its lines, `src/new.rs: a new file (1-240)`, and a deleted one is `a deleted file`. Its functions are not listed one by one, because each would repeat the path. Lines that a citation explains are at their stop, and the entry has the rest: `src/new.rs: a new file (1-240), but for what a citation explains`. A file that was there without a line and got some is not new, and is listed by item.

## Bounds

Source text is not trusted, so a tour has limits. None depends on time: the same range gives the same tour on every machine.

- **Reading.** A file is read as `rdm citation` reads it, with the same limits on size, steps and citations. A document is not read when either side is over 1 MiB, also when it did not change and is only cited.
- **Headings.** The headings of all documents, changed or cited, may take 64 MiB of memory, those of both sides together: about 150,000 headings of a few characters. A document of 1 MiB with nothing but such headings does not fit, and one with longer headings may. The documents are taken with the changed files, in path order: each changed document, and those that changed code cites. Then come the ones the other code of the head cites. Both sides of a document are read or neither, and they count once when they are the same. How much a document takes is judged before it is parsed, by its size and the number of its lines with a `#`, `=` or `-`, as if each were a heading. So one with many such lines, as a long list has, may be left out where its headings alone would fit. A later, smaller document may still fit. What counts against the 64 MiB is what the headings of a parsed document really take. Should that ever be more than there is room for, the document is left out and no other is read after it. A document left out is one of the files not analysed when it changed, and one of the cited documents not read when the head cites it.
- **Comparing.** Finding which lines of a file changed can take the product of its two line counts, without the start and end they share. A tour spends at most 10^10 on that, on the cheapest files first. In a file that is not reached, everything between the first and the last change is shown as changed. The tour names the file, and a warning goes to stderr. Such a file is over 100,000 lines long on both sides, or one of very many.
- **Items of one name.** To tell which of several items of one name is the same item, at most 64 of those around the same lines are compared, the first in the file. A line deleted from a later one may be shown at another of them, or as one no citation explains.
- **Text.** At most 4 MiB of sections and changed lines are shown, in the order of the tour. A changed line of a section counts once. A text that no longer fits is replaced by its line numbers, while a shorter one after it may still fit. The text of an added file that nothing cites is one such text, so it is shown whole or not at all. A section without its text is without the names of the sections beneath it too.
- **Places.** Where the changed lines are can take more than their text: each run of lines has a link that repeats the path of its file. All of it, with the names of the stops and of the code citing them, may come to 8 MiB, as the longest it can be on the page. The files are taken in path order. One that does not fit is listed as not analysed, with the reason `too-many-changes` and the number of its changed lines, and a later one may still fit. No section is said to have changed without its code when such a file cites it.
- **Lists.** Each list at the end has room for 1 MiB of detail. After that its entries are shorter:

  | List | What an entry still has |
  |---|---|
  | Changed files not analysed | Path, reason and number of changed lines, without the line numbers |
  | Citations that name no section | Path and line, without what is cited and what cites it |
  | Sections changed without the code citing them | Document and heading. The citations there is no room for are counted with their section |
  | Every list, on the page | The same text, without a link |

- **Names.** The names in one list may come to 8 MiB, about 20,000 files with paths of 50 characters. Five lists have this limit: the files not analysed, the files changed as a whole, the cited documents not read, and, of the broken citations and of the sections changed without their code, those with nothing but their line or heading. A list ends at the first name there is no room for, and no name after it is listed, however short. The tour says how many are left out, with the first and the last of them, a long one without its start: `Too many files not analysed to list them all: 525 more with 1575 changed lines, from web/f2076.txt to web/f2600.txt.` A file is listed with all its reasons, or left out and counted once.

  The changed documents without room for their headings have 8 MiB of their own among the files not analysed, so the names of other files cannot push them out. The list stays in path order, but the two kinds of file end apart, each with its own sentence and number. So a file of the one kind may be listed between the first and the last that are left out of the other.
- **Other files.** Three lists say how well the tour could look, and not what changed: the files read in part, the ones not searched for citations, and the ones the comparing limit left out. Each ends in the same way at 1 MiB.

A warning says how many texts were left out, how many files have the reason `too-many-changes`, how many documents had no room for their headings, and which lists end before their last name.

So the size of a tour is limited. The detail stays under 50 MiB, on the page and in the JSON, and the names under 8 MiB for each of the five lists, with 8 MiB more for the documents without room for their headings. The links of the plan documents come on top: they are your own, and not limited.

| Change | Page | JSON | Memory of the server |
|---|---|---|---|
| 3000 files of a language rdm does not read | 0.8 MB | 0.8 MB | 35 MB |
| 20,000 new files with paths of 50 characters | 3.4 MB | 3.0 MB | 65 MB |
| 20,000 new files with paths of 3800 characters | 9.0 MB | 8.1 MB | 250 MB |
| 20,000 files moved between such paths | 9.2 MB | 8.2 MB | 340 MB |
| 2000 files with 4000 broken citations each | 5.3 MB | 4.6 MB | 160 MB |
| 40 changed documents of 1 MiB with nothing but `# a` | 0.02 MB | 0.01 MB | 150 MB |

A file with some 5000 changed functions, or 20,000 separate changes, still fits with all its places.

The memory it takes to make a tour is not limited as a whole. It holds the list of files of both revisions, one changed file at a time whatever its size, and what the bounds above allow. The list of files and a single large file have no limit, and a server that is asked for several tours at once makes each on its own.

A tour of 115 files and 9400 changed lines, in a repository of 2150 files, takes about half a second.

## The page

`rdm serve` answers `GET /x/citations/projects/<project>/tour?base=<rev>&head=<rev>`. Without either revision the page is a form that asks for them. A revision left empty is the one the command takes. Each line number, citation and section links to what [annotates it](rest-api.md#code-location-annotations). `Accept: application/json` gives the JSON below, by the command's rules also when neither revision is given.

The page cannot take a phase or a task: the server knows no worktrees. `rdm review source --on <item>` prints the two revisions to use.

It shows the source to whoever may read from the server, the [level](rest-api.md#access-levels) `read`: see [the REST API](rest-api.md#the-tour-of-a-change).

## JSON

`rdm tour --format json`, shortened:

```json
{
  "base": "0123456789abcdef0123456789abcdef01234567",
  "head": "89abcdef0123456789abcdef0123456789abcdef",
  "note": null,
  "documents": "docs/**/*.md",
  "links_note": null,
  "stops": [
    {
      "document": "docs/landing.md",
      "heading": "refuse-a-stale-review",
      "title": "Refuse a stale review",
      "status": "unchanged",
      "lines": { "start": 12, "end": 15 },
      "text": [
        {
          "start": 12,
          "end": 15,
          "text": "## Refuse a stale review\n\nA review of another head is refused.\n\n"
        }
      ],
      "subsections": [{ "heading": "exceptions", "title": "Exceptions" }],
      "text_changes": [],
      "code": [
        {
          "path": "src/land.rs",
          "side": "head",
          "at_head": "there",
          "covers": {
            "kind": "function",
            "name": "Landing::refuse",
            "lines": { "start": 2, "end": 8 }
          },
          "citations": [{ "line": 2, "text": "Compares the reviewed head with the branch tip." }],
          "changes": [
            {
              "side": "head",
              "start": 6,
              "end": 6,
              "item": null,
              "text": "        self.compare()\n",
              "no_newline": false
            }
          ],
          "shown_at": null,
          "narrower_lines": 0
        }
      ],
      "linked_from": [
        {
          "document": "phase/auth/phase-1-design",
          "part": null,
          "links": ["rdm:src/docs/landing.md#refuse-a-stale-review"]
        }
      ]
    }
  ],
  "not_explained": {
    "code": [],
    "not_analysed": [],
    "whole_files": [],
    "broken": [],
    "more_broken": [],
    "unread": [],
    "sections": [],
    "more_sections": [],
    "file_citations": [],
    "partly_parsed": [],
    "skipped": [{ "reason": "no-language", "extension": "py", "count": 12 }]
  },
  "omitted": {
    "files": 0,
    "lines": 0,
    "sections": 0,
    "documents": 0,
    "undiffed": [],
    "unlisted": []
  }
}
```

Every key is always there. Lines count from 1.

- `note` is what to know of the range. `links_note` is why the plan documents could not be read; `linked_from` is then `null` at every stop.
- `heading` and `title` are `null` for the text above the first heading. `heading` is `""` for one with nothing in it a link could name.
- `status` is `unchanged`, `changed`, `added`, `removed`, `unknown` or `not-read`. When it is `not-read`, `heading` is what the code cites, `title`, `text` and `text_changes` are `null`, and both numbers in `lines` are 0.
- `lines` is the first and last line of the section's own text, and `subsections` the sections directly beneath it.
- `text` has the lines of the section's own text that did not change, in pieces of consecutive lines. A changed line is in its run in `text_changes`, and nowhere else. So the pieces and the runs of the section's side, which is `base` for a removed section and else `head`, are together the whole text, by their line numbers. `text` is `[]` when every line changed, and `null` when the output limit left it out. The JSON leaves out none of the lines that the text output does.
- `text_changes` is `null` when the text changed and there is no room to say where. Then `text` has every line, the changed ones too. When the status is `unknown`, `text_changes` is `[]` and `text` has every line, and it is not known which of them changed.
- `linked_from` has one entry for each plan document and part with a link to the section. `part` is the number of the part, and `null` for links that are in none. `links` has each link once, as it is written.
- `side` says which revision an item's name and lines are of: `head` when the head is known to have it, else `base`. The `at_head` of cited code is `there`, `gone`, or `unknown` when the head's file was not analysed or only in part. The `side` of a run is `base` for lines removed and `head` for lines added.
- A run is consecutive lines of one side. Its `text` includes the line feeds, and is `null` when the output limit left it out. `no_newline` is true when the last line of the file is in it and has no line feed.
- A run's `item` is the function or type it is in, where only a citation of the whole file explains it. It is `null` between items, and when the run is without its text. `shown_at` is `{ "document", "heading" }` of the stop that has the changes, and `narrower_lines` how many lines a nearer citation explains.

In `not_explained`:

- `code`: `{ "path", "items": [{ "item", "side", "changes" }] }`. `item` is as `covers`, and `null` between items. An added or deleted file has one, with the kind `file`, its path as the name and all its lines, also those that a citation explains; `side` says which of the two it is. The name of an item longer than 200 characters is cut, and starts with `…`.
- `not_analysed`: `{ "path", "reason", "lines", "changes" }`, `lines` being how many changed. The runs never have a text, and `omitted.lines` does not count them; `changes` is empty when there is no room for their numbers. Files whose names read the same have an entry each, with one `path`. The reason is `symlink`, `markdown`, `too-many-changes`, `too-many-headings`, or one of `rdm citation`'s.
- `whole_files`: `{ "path", "change", "from", "base", "head" }`. `change` is `moved`, `binary`, `submodule`, `empty`, or `unknown` for one that cannot be compared: a submodule, or a file its name does not find, when the source repository does not say what names its content. `from` is where a moved file was; `base` and `head` are the git objects.
- `broken`: a citation as `rdm citation` prints it, and `by_this_range`, which is `null` when the base's document was not read. `more_broken` has the others there is no room for, as `{ "path", "lines" }`, `lines` being the line numbers. `rdm citation from <path> --at <head>` says what they cite.
- `unread`: `{ "document", "reason", "citations" }` of each cited document that was not read. The reason is `too-large` or `too-many-headings`, and `citations` how many the head has of it.
- `sections`: `{ "document", "heading", "title", "citations", "more_citations" }`, with `{ "path", "line", "covers" }` of each citation, and how many more there are. Each one is a stop as well, unless its document has the reason `too-many-changes`. `more_sections` has the others there is no room for, as `{ "document", "headings" }`. `rdm citation to <document> --at <head>` lists what cites them.
- `file_citations`: `{ "path", "lines", "sections" }`, `lines` being how many.
- `partly_parsed` and `skipped`: as `rdm citation` prints them. The line is that of the head, or of the base when only the base has a syntax error.

`omitted` is what the [bounds](#bounds) left out:

- `files`: how many files have the reason `too-many-changes`.
- `lines` and `sections`: how many are without their text.
- `documents`: how many documents, changed or cited, were not read because there is no room for their headings.
- `undiffed`: the files of the comparing limit.
- `unlisted`: `{ "list", "reason", "count", "lines", "first", "last" }` of each list that ends before its last name, in the order of the lists: `not_analysed`, `whole_files`, `more_broken`, `unread`, `more_sections`, `partly_parsed`, `skipped` or `undiffed`. `count`, `first` and `last` are of what is not in it, and `first` and `last` start with `…` where a long one is cut:

  | `list` | `count` counts | `first` and `last` |
  |---|---|---|
  | `more_broken` | Lines with a broken citation, each once | `<path>:<line>` |
  | `more_sections` | Sections | `<document>#<heading>`, or the document for the text above its first heading |
  | `skipped` | Files | An extension |
  | The others | Files, each once, also one with two reasons in `not_analysed` | A path |

  `lines` is how many changed lines the files left out of `not_analysed` have, and 0 for every other list. `reason` is `too-many-headings` for the documents left out of `not_analysed` for their headings, and `null` for its other files and every other list. So `not_analysed` can have two entries, the one with `null` first, and a file of the one kind may be listed between `first` and `last` of the other.

The text output and the page show control characters, and those that change the direction of text, as an escape such as `\u{1b}`. The JSON of a tour has them as they are. Warnings and refusals show them as an escape in every format.

The operation behind the command is `tour.show`, of the built-in `citations` extension.

## Errors

Every refusal exits 1. The refusals of [`rdm citation`](citations.md#errors) about the project, its source and the glob apply too:

| Code | Cause |
|---|---|
| `citations.revision-missing` | The source repository does not hold the base or the head. A server also gives it for a commit on no branch or tag |
| `citations.revision-unreachable` | Only at the command line: the base or the head is a commit on no branch or tag, and not part of `HEAD` |
| `citations.no-default-branch` | No base was given, and the source repository does not hold its default branch. Set it with `rdm project update <project> --source-branch <branch>`, or pass `--base` |
| `citations.no-common-base` | No base was given, and the head has no commit in common with the default branch |
| `citations.no-review-source` | `--on` in a build without worktrees, or where there are none, such as over HTTP |

A refusal of `rdm review source --on` is passed on under its own code, such as the one for an item without a worktree.

## What it does not do

- It does not judge whether the change is right, or whether the section still describes it.
- It does not find code that was moved to another place.
- It does not replace the diff: `git diff` has the lines around a change of code, and the changes of mode.
