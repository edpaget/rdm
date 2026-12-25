# Tour contents

A [tour](tours.md) has two parts: the stops, which are the sections of documents with the code that cites them, and the lists of what it cannot explain. Together they name everything that changed, as far as there is [room for the names](tour-bounds.md#names).

## The stops

A section is a stop when changed code cites it, or when its own text changed. Its own text ends at the next heading, so a change under a sub-heading makes only that one a stop. Documents come in the order of their paths, and sections in the order of the document. A removed section follows the one that was before it.

A stop shows:

- the title, and what became of the text;
- [the text](#the-text-of-a-section) at the head, or at the base for a removed section, and the names of the sections directly beneath it;
- each item that cites the section, with the text of its citations and its changed lines;
- the plan documents that [link to the section](links.md#headings).

| Printed | In JSON | The text |
|---|---|---|
| `text unchanged` | `unchanged` | Is the same on both sides |
| `text changed` | `changed` | Has other lines at the head |
| `added`, `removed` | the same | Is of a section that only one side has |
| `text not compared` | `unknown` | May have changed. The document did, or may have, and the tour cannot say in which sections, as when it became binary |
| `not read` | `not-read` | Is not shown, because [the document is not read](tour-bounds.md#documents-that-are-not-read). Nobody knows then whether it has the section |

In a document that was moved and edited, every section is `removed` at the old path and `added` at the new one. One that was only moved has no stops of its own, and the citations of its old path are broken.

**An item that cites two sections** has its changed lines at the first of the two stops. The other one says where they are.

**An item inside another** can have a citation of its own. Its lines are then at the stop of that citation, and the outer item only counts them.

**A citation of the whole file** may explain lines all over it. They are shown under the item they are in, such as `in plain:`, or under `between items:`. Lines without [room for their text](tour-bounds.md#text) are under `item not shown:`.

**Code that is gone** is marked `gone at the head`. If the file at the head could not be analysed, or only in part, the code may still be there. The tour then says that it shows the code as the base has it.

The removed and added lines of an item are shown together. Runs of lines of code that are all empty are only named, as in `(blank: +7, +12-13)`.

### The text of a section

A section whose text did not change is quoted whole, however long it is. One that was added or removed as a whole is quoted too, with a sentence such as `Lines 3-6, all added.`

Of any other section with changed lines, the tour shows each of these in its place, with up to three unchanged lines before and after it:

```console
$ (echo "# Recovery"; seq -f "Step %g." 20) > code/docs/recovery.md && git -C code add docs && git -C code commit -q -m "Add steps"
$ git -C code checkout -q -b edit-step && sed -i.bak "s/Step 9\./Step nine./" code/docs/recovery.md && git -C code commit -q -a -m "Edit a step"
$ rdm tour --head edit-step
…
## docs/recovery.md#recovery — Recovery (text changed)
### Its text: docs/recovery.md
14 unchanged lines of 1-21 left out:
      …
      7  Step 6.
      8  Step 7.
      9  Step 8.
    -10  Step 9.
    +10  Step nine.
     11  Step 10.
     12  Step 11.
     13  Step 12.
      …
## What this tour cannot explain
…
```

A line with `-`, and any line of a removed section, has its number at the base. All others have that of the head. `…` stands where lines were left out. When none were, the sentence above the lines is not there either.

If there is [no room to say which lines changed](tour-bounds.md#places), the section is quoted whole, and a sentence says so. If there is no [room for its text](tour-bounds.md#text), its changed lines are shown alone, as far as they fit.

## What it cannot explain

Every tour ends with these lists. An empty one says `None.`, but for the cited documents not read: that list is there only when it has an entry.

| List | Holds |
|---|---|
| Changed code no citation covers | The lines that nothing explains, by file and item, and those of an [added or deleted file](#added-and-deleted-files) as one entry |
| Changed files not analysed | Each file with the reason and the number of its changed lines |
| Files changed as a whole | Moved, binary and empty files, submodules, and files that cannot be compared |
| Citations that name no section | Every broken citation at the head, and whether this change broke it, if that is known |
| Cited documents not read | The documents that the head cites and the tour [did not read](tour-bounds.md#documents-that-are-not-read), whether they changed or not. Each has the number of its citations, which were not looked up: any may be broken |
| Sections changed without the code citing them | Those where the code may have to follow, or that no code cites |
| Covered only by a citation of the whole file | Files with lines that only such a citation explains, which may say little about them |
| Files read in part | Changed or citing files with a syntax error |
| Files not searched for citations | The files of the head that could not be searched, counted by reason and extension |

The line at the top of the tour counts the changed lines of each kind, and apart from them the files that changed as a whole and those that cannot be compared. Files that their list has [no room to name](tour-bounds.md#names) are counted there too.

### Added and deleted files

An added file of code is one entry with all its lines, `src/new.rs: a new file (1-240)`, and a deleted one is `a deleted file`. The items in it are not named. Lines that a citation explains are at their stop, and the entry has the others: `src/new.rs: a new file (1-240), but for what a citation explains`.

A file that was there without a line, and got some, is not a new file. Its lines are listed by item.
