# Citation lookup

`rdm citation` looks up the [citations](citations.md) of one commit of a project's source repository: which code cites a section, and which sections a file cites. It changes nothing, and a lookup that finds nothing, or something broken, still exits with 0.

## Commands

Each takes `--project <project>` and `--at <rev>`, which is `HEAD` when left out. `--format human` and `--format table` print the same text.

The text shows control characters except tabs, and those that change the direction of text, as an escape such as `\u{1b}`. [JSON](#json) has them as they are. Warnings and refusals show them as an escape in every format.

**`rdm citation to <document>[#<heading>]`** lists the citations of a document, or of one section without the headings beneath it:

```console
$ rdm citation to docs/login.md#refuse-a-locked-account
Revision: <sha>
Place           Covers                        Section                                Text
src/login.rs:4  function Login::refuse (4-8)  docs/login.md#refuse-a-locked-account  Checked before the password, so the answer does not depend on it.
```

If there is no such document or heading, the citations of it are listed all the same, with a warning on stderr. That finds the code to correct after a heading was renamed.

**`rdm citation from <file>`** lists what a source file cites, or says why the file was not searched.

**`rdm citation list`** lists every citation, with the broken ones apart, and every section that no code cites. A citation is broken when its document or its heading does not exist.

```console
$ rdm citation list
Revision: <sha>
Documents: docs/**/*.md
## Citations
Place           Covers                        Section                                Text
src/login.rs:4  function Login::refuse (4-8)  docs/login.md#refuse-a-locked-account  Checked before the password, so the answer does not depend on it.
## Broken
No citation is broken.
## Uncited sections
### docs/login.md
#login — Login
#count-failures — Count failures
## Not analysed
Every file was analysed.
```

All three also list the files that [could not be searched](citations.md#which-files-are-read), or only in part.

## JSON

```console
$ rdm citation to docs/login.md#refuse-a-locked-account --format json
{
  "citations": [
    {
      "broken": null,
      "covers": {
        "kind": "function",
        "lines": {
          "end": 8,
          "start": 4
        },
        "name": "Login::refuse"
      },
      "document": "docs/login.md",
      "heading": "refuse-a-locked-account",
      "line": 4,
      "path": "src/login.rs",
      "text": "Checked before the password, so the answer does not depend on it.",
      "title": "Refuse a locked account"
    }
  ],
  "documents": "docs/**/*.md",
  "not_analysed": [],
  "partly_parsed": [],
  "revision": "<sha>",
  "target": {
    "broken": null,
    "document": "docs/login.md",
    "heading": "refuse-a-locked-account",
    "title": "Refuse a locked account"
  }
}
```

Every key is always there.

| Key | Holds |
|---|---|
| `revision` | The commit that was read |
| `documents` | The glob of the documents |
| `target` | What was asked for. Its `heading` and `title` are `null` for a whole document |
| `citations` | The citations, in the order of paths and then of lines |
| `line` | The line of the citation, from 1 |
| `title` | The heading as it is read, or `null` when `broken` is not. After 200 characters it is cut and ends with `…` |
| `covers` | The code. Its `kind` is that of the item, or `file` for a whole file, whose `name` is its path. The last line, `end`, belongs to it |
| `broken` | `null`, `document-missing` or `heading-missing` |
| `not_analysed` | How many files were not searched, by reason and extension. An entry is `{ "reason": "no-language", "extension": "py", "count": 12 }`. The extension is in lower case, or `null` when there is none |
| `partly_parsed` | The files with a syntax error, and the first line that was not understood. An entry is `{ "path": "src/part.rs", "line": 40 }` |

The other two commands differ in this:

| Command | Differs |
|---|---|
| `from` | `path` in place of `target`. `not_analysed` is one reason or `null`. For a markdown file it is `markdown` |
| `list` | No `target`. `uncited` lists the sections without a citation, each with `document`, `heading`, `title` and `lines`. An entry of `not_analysed` has the `paths` |

Extensions can call the same lookups as the operations `citation.to`, `citation.from` and `citation.list`.

## Errors

The commands print the message and exit with 1. An extension that calls the operation gets the code.

| Code | Message | Cause |
|---|---|---|
| `citations.project-not-found` | `project not found: <project> …` | The plan repo has no such project |
| `citations.no-source-repo` | `citations are read from the project's source repository, and there is none to read …` | The project's source repository is not on this machine, or this rdm was built without `git` |
| `citations.revision-missing` | `` the revision `<rev>` is not in … `` | The source repository does not have the revision. A server also gives this answer for a commit that [no branch or tag leads to](../server/source-revisions.md#what-a-client-may-name) |
| `citations.revision-unreachable` | `` the revision `<rev>` is in … but on no branch, remote-tracking branch or tag … `` | Only at the command line. [Which files are read](citations.md#which-files-are-read) has the rule. Create a branch at the commit to read it |
| `citations.invalid-location` | `` `citations.documents` … `` | The key is no valid glob |
| `citations.not-a-document` | `` `<path>` is not a document code can cite … `` | `to` was given something else than a document |
| `citations.file-missing` | `` `<path>` is not in revision <sha> … `` | `from` was given a path the commit does not have |
| `citations.not-a-file` | `` `<path>` is a directory … `` | `from` was given a directory, a symbolic link or a submodule |
| `citations.invalid-path` | `… write a path from the source repository's root` | The path is absolute, has an empty, `.` or `..` part, or no heading follows the `#` |
