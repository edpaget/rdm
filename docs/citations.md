# Citing documents from code

A code comment can cite a section of a document in the same repository, to say that the code below it implements what the section says. `rdm citation` looks the citations up in both directions: which code cites a section, and which sections a file cites. The document names no code, so it does not have to change when the code moves. [`rdm tour`](tours.md) shows a whole change in the order of the sections its code cites.

```bash
rdm citation to docs/landing.md#refuse-a-stale-review --project web   # the code citing a section
rdm citation to docs/landing.md --project web                         # the code citing any section of a document
rdm citation from src/land.rs --project web                           # what a file cites
rdm citation list --project web                                       # everything, with what is broken or uncited
```

## Writing a citation

A citation is the document's path from the repository root, `#`, and the heading, in any comment:

```rust
impl Landing {
    // docs/landing.md#refuse-a-stale-review
    // Compares the reviewed head with the branch tip, so a commit pushed after
    // the review is caught.
    fn refuse(&self) -> bool {
```

The heading is written as GitHub writes it in a link: lower case, spaces as `-`, punctuation dropped, and `-1`, `-2` … on a heading whose text the document has used before. It is compared as written, so `#Refuse-A-Stale-Review` names no heading.

These are not citations:

- a path without a heading;
- a path [`citations.documents`](#which-documents-can-be-cited) does not match;
- a path with a `:` in it, such as a URL or an `rdm:src/…` link, whatever the glob matches;
- a path that starts with `/` or `./`, or has a `..` segment;
- a path in a string literal, or anywhere in a markdown file;
- one split over two lines.

### Its text

When nothing but punctuation comes before the citation on its line, its text is what follows it: the rest of the line and the next lines, up to an empty line or a line that starts with another citation. Empty lines directly after the citation are skipped. Citations that follow each other with nothing between them share the text after the last one.

When words come before it, as in `// Landing refuses a stale review (docs/landing.md#refuse-a-stale-review).`, its text is the whole paragraph.

A text longer than 4000 characters is cut, and ends with `…`.

## What a comment covers

Each citation is reported with the code its comment covers, by kind, name and lines:

| The comment | Covers |
|---|---|
| Directly above an item, or above its attributes | That item |
| After code on its line | The innermost item that code is in |
| A Rust `//!` comment | The module it documents, or the file |
| Anywhere else, such as in a function's body or at the top of a file with an empty line after it | The innermost item around it, else the file |

An item is what the language definition calls one. For Rust that is a function, struct, enum, enum variant, union, field, trait, impl, type alias, constant, static, module, macro definition and a macro call outside a function. A name is qualified by what the item is in, such as `Landing::refuse`. The lines include the comments and attributes attached to the item.

## Which files are read

rdm reads one commit, never the working tree: `HEAD` of the project's source repository, or the revision `--at` names, which has to be in the history of a branch, a remote-tracking branch, a tag or `HEAD`. Inside a worktree of the project that is the worktree's own `HEAD`. The source repository is the one rdm resolves for the project everywhere else: the checkout the command runs in when it is the project's source, else the project's configured local `source.repo`.

Every file of that commit is searched but markdown files, symlinks and submodules. A file rdm cannot search is counted by reason and extension, never reported as citing nothing:

| Reason | Meaning |
|---|---|
| `no-language` | No language definition reads its extension |
| `not-text` | It is not UTF-8 |
| `name-not-text` | Its name is not UTF-8, or reads like that of another file whose name is not |
| `too-large` | It is over 1 MiB and may hold a citation |
| `too-complex` | It may hold a citation, and takes too many steps to parse |
| `too-many-citations` | Its citations, each with its text and the name of the code it covers, come to over 1 MiB |

What a file may take to parse is a number of steps for its size, not a time, so the answer is the same on every machine. Ordinary code takes less than a fifth of it. A file that goes over is broken or made up, such as one of thousands of brackets that are never closed.

A file with too many citations is left out whole, and by every lookup, also one for a section it does not cite. At 5000 citations it always has too many, and earlier when they share a long text.

rdm ships a definition for Rust (`.rs`).

A file with a syntax error is still searched, and listed with the first line the parser could not read. What is there may be missing or placed under the wrong item. Only a file that may hold a citation is parsed, so one without is not listed.

## Which documents can be cited

The `citations.documents` key of `rdm.toml` is one glob, in the [scope syntax](guidance.md#scopes), from the source repository's root. It is `docs/**/*.md` when unset, and can be set for the whole plan repo or for one project:

```bash
rdm config set citations.documents "specs/**/*.md" --project web
```

Only the markdown files it matches (`.md` and `.markdown`) are documents.

## The commands

All three take `--project` and `--at <rev>`, change nothing, and print a table, or JSON with `--format json`. `--format table` prints the same text as `human`.

The text shows control characters, and those that change the direction of text, as an escape such as `\u{1b}`. The [JSON output](#json) has them as they are. Warnings and refusals show them as an escape in every format.

**`rdm citation to <path>[#<heading>]`** lists the citations of a document or of one section. A section's citations are those naming that heading, not those naming a heading beneath it. When the document or the heading does not exist, the citations of it are still listed, with a warning on stderr that names what is missing: that is how to find the code to correct after renaming a heading.

**`rdm citation from <path>`** lists what a source file cites, or says why the file was not analysed.

**`rdm citation list`** lists every citation, the broken ones apart, and every section no citation names. A citation is broken when the document or the heading does not exist. The command exits 0 whatever it finds: it reports, and leaves it to the reader whether a section should be cited.

## JSON

`rdm citation to docs/landing.md#refuse-a-stale-review --format json`:

```json
{
  "revision": "0123456789abcdef0123456789abcdef01234567",
  "documents": "docs/**/*.md",
  "target": {
    "document": "docs/landing.md",
    "heading": "refuse-a-stale-review",
    "title": "Refuse a stale review",
    "broken": null
  },
  "citations": [
    {
      "path": "src/land.rs",
      "line": 2,
      "document": "docs/landing.md",
      "heading": "refuse-a-stale-review",
      "title": "Refuse a stale review",
      "text": "Compares the reviewed head with the branch tip, so a commit pushed after\nthe review is caught.",
      "covers": {
        "kind": "function",
        "name": "Landing::refuse",
        "lines": { "start": 2, "end": 8 }
      },
      "broken": null
    }
  ],
  "not_analysed": [
    { "reason": "no-language", "extension": "py", "count": 12 }
  ],
  "partly_parsed": [
    { "path": "src/part.rs", "line": 40 }
  ]
}
```

- `broken` is `null`, `document-missing` or `heading-missing`. `title` is `null` when `broken` is not, and in `target` for a whole document. One longer than 200 characters is cut, and ends with `…`.
- `citations` is in path order, then line order. Lines count from 1, and `end` is the last line of the item.
- `covers.kind` is the item's kind, or `file` for a whole file, whose `name` is its path.
- `extension` is in lower case, and `null` for files without one.

`from` prints `path` in place of `target`, and its `not_analysed` is one reason or `null`; for a markdown file it is `markdown`. `list` prints no target. It adds `uncited`, a list of `{ "document", "heading", "title", "lines" }` in document order, and `paths` in each entry of `not_analysed`.

The operations behind the commands are `citation.to`, `citation.from` and `citation.list`, of the built-in `citations` extension (`rdm-ext-citations`, cargo feature `ext-citations`).

## Errors

Every refusal exits 1:

| Code | Cause |
|---|---|
| `citations.project-not-found` | The plan repo has no such project |
| `citations.no-source-repo` | The project has no source repository on this machine, or this rdm is built without `git` |
| `citations.revision-missing` | The source repository does not hold the revision. A server also gives it for a commit on no branch or tag ([why](rest-api.md#policy)) |
| `citations.revision-unreachable` | Only at the command line: `--at` names a commit on no branch or tag that is not part of `HEAD`, such as a stash. Create a branch at it to read it |
| `citations.invalid-location` | `citations.documents` is not a valid glob |
| `citations.not-a-document` | `to` was given a path that is no markdown file `citations.documents` matches |
| `citations.file-missing` | `from` was given a path the revision does not hold |
| `citations.not-a-file` | `from` was given a directory, a symlink or a submodule |
| `citations.invalid-path` | The path is absolute or has a `..` segment, or `#` is followed by no heading |

## What it does not do

- It does not judge whether the code does what the section says.
- It does not fail a build on a broken citation or an uncited section.
- It reads no language but Rust. Another one is a definition in `rdm-ext-citations`: a tree-sitter grammar, the file extensions, a query that marks its comments, items and attributes, and how its comments open. Any other parser can be used through the same interface.
