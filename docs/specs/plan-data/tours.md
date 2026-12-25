# Tours

`rdm tour` shows a change of the source code in the order of the documents that explain it. Each section that the changed code [cites](citations.md) is a stop, with the lines it explains. What no citation explains comes last. Every file whose content changed is named, as long as its list has [room for the name](tour-bounds.md#names).

```console
$ rdm tour --head fix-limit
# Tour of a change
Base: <sha>
Head: <sha>
Documents: docs/**/*.md
Sections with a change: 1. Changed lines: 0 of the documents, 2 of code a citation explains, 0 of code none explains, 0 not analysed.
## docs/login.md#refuse-a-locked-account — Refuse a locked account (text unchanged)
…
### src/login.rs: function Login::refuse (4-8)
Line 4: Checked before the password, so the answer does not depend on it.
Its changed lines:
    -7          self.failures > 5
    +7          self.failures >= 5
## What this tour cannot explain
…
```

The command changes nothing, and exits with 0 whatever it finds. It does not judge the change, and a line without an explanation may need none. A tour does not replace the diff: it has neither the lines around a change of code nor changes of the mode.

[Tour contents](tour-contents.md) says what is shown, [tour bounds](tour-bounds.md) how much, and [tour output](tour-output.md) in which form.

## Which range it shows

A tour compares two commits of the project's source repository, never uncommitted changes.

| Option | The commit |
|---|---|
| `--head <rev>` | The one to show. Without it, `HEAD`, which in a worktree is that of the worktree |
| `--base <rev>` | The one to compare with. Without it, the commit where the head left the default branch of the source repository |
| `--on <phase or task>` | Both, as `rdm review source --on` finds them for the item. The item needs a worktree. Neither of the other two can be given with it |

As for [citations](citations.md#which-files-are-read), a named revision has to be one that a branch or a tag leads to. Others are refused, such as a stash. To see the tour of one, create a branch at it. A server answers otherwise, and [takes fewer forms of a revision](../server/source-revisions.md#what-a-client-may-name).

A base that the head does not contain has changes of its own, and the tour shows them reversed. A note says so, and names the last commit the two share, if there is one. With that one as `--base` the reversed changes are gone.

## Which changes it shows

| Change | How it appears |
|---|---|
| Lines added or removed | Each line once, at a stop or among what the tour cannot explain |
| A file added or deleted | All its lines. Those of code that nothing explains are [one entry](tour-contents.md#added-and-deleted-files) |
| A file moved without an edit | One entry with both paths, and no lines |
| A file moved and edited | All lines removed at the old path, and all lines added at the new one |
| A binary file, a submodule or an empty file | One entry, and no lines. A file that is binary on one side counts as binary |
| A file whose name is not UTF-8 | The same. If it is a text, its lines are counted, and it is listed as not analysed |
| A file that became a symbolic link, or the other way round | A removal and an addition. The target of the link is its one line |
| The line feed at the end of a file | A change of the last line, with a remark where it is missing |
| Only the mode, such as the executable bit | Not at all |

A line that moved is a line removed and a line added. When the names of several files read the same because they are not UTF-8, they cannot be told apart. All lines of each are counted when more than one of them changed, and nothing is shown when one only took the name of another.

## Where a changed line goes

The first of these that applies decides:

1. **The file cannot be analysed.** That is so for the [reasons of citations](citations.md#which-files-are-read), for a symbolic link, for a markdown file that is no document, and for a file there is [no room](tour-bounds.md#limits) for. Its line numbers are listed with the reason. The two sides of a file are judged each for itself, but those of a [document that is not read](tour-bounds.md#documents-that-are-not-read) together.
2. **The file is a document.** The line goes to the innermost section around it. The text above the first heading is a section without a heading.
3. **The line was added.** It goes to the section cited by the innermost item around it that has a citation. The file is the outermost item. Comments, attributes and empty lines in an item count like any other line.
4. **The line was removed.** The items around it are asked from the innermost on. If the head still has the item, rule 3 applies to what the item cites there. If not, its own old citations count: a deleted function is shown at the section it cited.
5. **Nothing explains it.**

A [broken](citation-lookup.md#commands) citation explains nothing. An item is the same on both sides when it has the same kind and name. If a side of the file has several of them, it is the one that holds the most unchanged lines of the other's code. Between equals, the unchanged lines of the comments and attributes above it count too, and then the first in the file is taken. One that holds no unchanged line of the other is another item.
