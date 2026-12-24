# Tour bounds

A [tour](tours.md) has limits, because it is made from source text that nobody vouches for. They leave out detail, never the name of a file, section or broken citation that changed. None depends on time, so the same range gives the same tour on every machine.

## Limits

| What is limited | To | What is beyond it |
|---|---|---|
| Reading a file | The [limits of citations](citations.md#which-files-are-read) | Is listed as not analysed |
| Reading a document | 1 MiB | Is listed as not analysed |
| [Comparing](#comparing) the lines of files | 10,000,000,000 steps in all | Is shown as changed from the first to the last change |
| [Text](#text) of sections and lines | 4 MiB in all | Is replaced by line numbers |
| [Places](#places) of changes | 8 MiB in all | The file is listed as not analysed |
| Each [list](#lists) at the end | 1 MiB of detail | Has shorter entries |
| Each of [three other lists](#lists-that-are-cut) | 1 MiB | Is left out, and counted |

There is no limit on the names, because leaving one out would hide a change. They grow with the number of changed files, broken citations and changed sections. The links from plan documents are not limited either, and nor is the memory that making a tour takes.

A warning on stderr says what was left out, and [`omitted`](tour-output.md#json) in the JSON does too.

## What is left out

### Comparing

To find which lines of a file changed can take as many steps as its two line counts multiplied, without the equal lines at the start and the end. The cheapest files are compared first. In a file that is not reached, all lines between its first and its last change are shown as changed, and the tour names the file. This happens only to files of very many lines, or to very many files.

### Text

Text is shown in the order of the tour. One that no longer fits is replaced by its line numbers, and a shorter one after it may still fit. A section without its text does not name the sections beneath it either.

### Places

Where the changed lines are can take more room than the lines, because each run of lines has a link with the path of its file. The limit covers these, the names of the stops, and the names of the code that cites them, each counted at the longest it can be on the page.

Files are taken in the order of their paths. One that does not fit is listed as not analysed, with the reason `too-many-changes` and the number of its changed lines. A later one may still fit. If such a file cites a section that changed, that section is not listed as changed without its code.

### Lists

When a list has no more room, its entries become shorter. None is missing.

| List | What an entry still has |
|---|---|
| Changed files not analysed | The path, the reason and the number of changed lines |
| Citations that name no section | The path and the line of the citation |
| Sections changed without the code citing them | The document and the heading. Citations there is no room for are counted |
| Any list, on the page | The same text without a link |

### Lists that are cut

Three lists say how well the tour could look, and not what changed: the files read in part, the files not searched for citations, and the files that the comparing did not reach. Each ends at its limit. The tour then says how many files are missing, and names the first and the last.
