# Tour bounds

A [tour](tours.md) has limits, because it is made from source text that nobody vouches for. What there is no room for loses its detail first: its text, the places of its lines, its links. Names give way last, and a list that ends before its last name says so. No limit depends on time, so the same range gives the same tour on every machine.

## Limits

| What is limited | To | What is beyond it |
|---|---|---|
| Reading a file | The [limits of citations](citations.md#which-files-are-read) | Is listed as not analysed |
| Reading a document | 1 MiB on each side | [Is not read](#documents-that-are-not-read) |
| [Headings](#headings) of the documents | 64 MiB of memory in all | The document is not read |
| [Comparing](#comparing) the lines of files | 10,000,000,000 steps in all | Is shown as changed from the first to the last change |
| Items of one kind and name around the same lines, when a side has several | The first 64 in the file | Is not compared. A line removed from such an item may be shown at another one of the name, or as one that nothing explains |
| [Text](#text) of sections and lines | 4 MiB in all | Is replaced by line numbers |
| [Places](#places) of changes | 8 MiB in all | The file is listed as not analysed |
| Detail of each [list](#lists) at the end | 1 MiB | Has shorter entries |
| [Names](#names) in each of five lists | 8 MiB | Is counted. The list ends |
| Each of [three other lists](#lists-that-are-cut) | 1 MiB | Is counted. The list ends |

The links from plan documents are not limited. Nor is the memory for the list of files and for a single large file.

Warnings on stderr count the texts that were left out, the files with too many changes to show where each one belongs, and the documents without room for their headings. They also name the lists that end early, and the files that the comparing did not reach. The end of the tour says the same, and [`omitted`](tour-output.md#what-was-left-out) in the JSON does too.

## What is left out

### Documents that are not read

A document is not read when it is over 1 MiB, or when there is no room for its [headings](#headings). What became of a section takes both sides, so both are read or neither.

The tour names such a document

- among the files not analysed, with the number of its changed lines, when it changed;
- among the cited documents not read, when code at the head cites it, also if it did not change;
- at a stop that is [`not read`](tour-contents.md#the-stops), when code that changed cites it.

If the change deleted the document, citations that the head still has of it are broken instead, and it is not known whether the change broke them.

### Headings

The headings of all documents that are changed or cited have 64 MiB together, those of both sides. That is about 150,000 headings of a few characters. A document that is the same on both sides counts once.

The changed files are taken in the order of their paths: each one that is a document, and the documents that each other one cites. Then come the documents that the rest of the code at the head cites. One that does not fit is not read, and a smaller one after it may still fit.

Whether a document fits is judged before its headings are looked for, by its size and the number of its lines that have a `#`, `=` or `-`, as if each were a heading. So one with many such lines, as a long list has, may be left out although its headings alone would fit. One that is read takes only the room that its headings need.

### Comparing

To find which lines of a file changed can take as many steps as its two line counts multiplied, without the equal lines at the start and the end. The cheapest files are compared first. In a file that is not reached, all lines between its first and its last change are shown as changed, and the tour names the file.

### Text

Text is shown in the order of the tour. One that no longer fits is replaced by its line numbers, and a shorter one after it may still fit. A changed line of a section takes its room once. Neighbouring lines of an added or deleted file that nothing explains are one text, shown whole or not at all. A section without its text does not name the sections beneath it either.

### Places

Where the changed lines are can take more room than the lines, because each run of lines has a link with the path of its file. The limit covers these, the names of the stops, and the names of the code that cites them, each counted at the longest it can be on the page.

Files are taken in the order of their paths. One that does not fit is listed as not analysed, with the reason `too-many-changes` and the number of its changed lines. A later one may still fit. If changed code in it cites a section that changed, that section is not listed as changed without its code.

### Lists

When a list has no more room for detail, its entries become shorter.

| List | What an entry still has |
|---|---|
| Changed files not analysed | The path, the reason and the number of changed lines |
| Citations that name no section | The path and the line of the citation |
| Sections changed without the code citing them | The document and the heading. Citations there is no room for are counted |
| Any list, on the page | The same text without a link |

### Names

The names in one list have 8 MiB, which is about 20,000 files with paths of 50 characters. These five have this limit:

| List | Which of its entries |
|---|---|
| Changed files not analysed | All |
| Files changed as a whole | All |
| Cited documents not read | All |
| Citations that name no section | Those with [only their path and line](#lists) |
| Sections changed without the code citing them | Those with [only their document and heading](#lists) |

A list ends at the first name there is no room for, and no name after it is listed, however short. The tour then says how many are left out, with the first and the last: `Too many files not analysed to list them all: 454 more with 908 changed lines, from web/d265/f46.txt to web/d269/f99.txt.` [Why](../../decisions/a-tour-ends-its-lists-of-names.md) is a decision. A file that is not analysed for two reasons is listed with both, or left out and counted once.

Changed documents without room for their headings have 8 MiB of their own among the files not analysed, so that other names cannot push them out. The list stays in the order of the paths, but the two kinds end apart, each with its own sentence. So a file of one kind may be listed between the first and the last that are left out of the other.

### Lists that are cut

Three lists say how well the tour could look, and not what changed: the files read in part, the files not searched for citations, and the files that the comparing did not reach. Each has 1 MiB, and ends in the same way as a list of names.
