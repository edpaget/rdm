# Tour contents

A [tour](tours.md) has two parts: the stops, which are the sections of documents with the code that cites them, and the lists of what it cannot explain. Together they name everything that changed.

## The stops

A section is a stop when changed code cites it, or when its own text changed. Its own text ends at the next heading, so a change under a sub-heading makes only that one a stop. Documents come in the order of their paths, and sections in the order of the document. A removed section follows the one that was before it.

A stop shows:

- the title, and the state of the text: `unchanged`, `changed`, `added`, `removed` or `unknown`, which is printed as `text not compared`;
- the text at the head, or at the base for a removed section, and the names of the sections directly beneath it;
- the changed lines of the text, unless the whole section was added or removed;
- each item that cites the section, with the text of its citations and its changed lines;
- the plan documents that [link to the section](links.md#headings).

The state is `unknown` when the document changed and the tour cannot say in which sections, such as one that became binary. In a document that was moved and edited, every section is `removed` at the old path and `added` at the new one. One that was only moved has no stops of its own, and the citations of its old path are broken.

**An item that cites two sections** has its changed lines at the first of the two stops. The other one says where they are.

**An item inside another** can have a citation of its own. Its lines are then at the stop of that citation, and the outer item only counts them.

**A citation of the whole file** may explain lines all over it. They are shown under the item they are in, such as `in plain:`, or under `between items:`.

**Code that is gone** is marked `gone at the head`. If the file at the head could not be analysed, or only in part, the code may still be there. The tour then says that it shows the code as the base has it.

The removed and added lines of an item are shown together. Empty lines among them are only named, as in `(blank: +7, +12-13)`.

## What it cannot explain

Every tour ends with these lists. An empty one says `None.`

| List | Holds |
|---|---|
| Changed code no citation covers | The lines that nothing explains, by file and item |
| Changed files not analysed | Each file with the reason and the number of its changed lines |
| Files changed as a whole | Moved, binary and empty files, submodules, and files that cannot be compared |
| Citations that name no section | Every broken citation at the head, and whether this change broke it |
| Sections changed without the code citing them | Those where the code may have to follow, or that no code cites |
| Covered only by a citation of the whole file | Files with lines that only such a citation explains, which may say little about them |
| Files read in part | Changed or citing files with a syntax error |
| Files not searched for citations | The files of the head that could not be searched, counted by reason and extension |

The line at the top of the tour counts the changed lines of each kind, and the files that changed as a whole.
