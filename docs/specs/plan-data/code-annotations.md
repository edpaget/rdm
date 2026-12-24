# Code annotations

`rdm backlinks src/<path>` lists what the plan repo says about a source file: the links to it in documents, and the review comments on it. The answer says of each entry at which revision and on which lines it was written, so the reader can judge whether it still fits.

```console
$ rdm plan create first-try --title "First try" --implements task/fix-login --body 'Change [the limit](rdm:src/src/login.rs#L6-L8) that [this section](rdm:src/docs/login.md#count-failures) describes.' --no-edit
…
$ rdm backlinks src/src/login.rs
Document        Where  Link                        Level
plan/first-try  body   rdm:src/src/login.rs#L6-L8  range
$ rdm backlinks 'src/docs/login.md#count-failures'
Document        Where  Link                                  Level
plan/first-try  body   rdm:src/docs/login.md#count-failures  heading
```

The path begins at the root of the source repository. `@<rev>`, lines and a heading can follow it, as in [a link](links.md#source-links). An `@` or `#` in the path itself is refused.

## Matching

| What | Found when |
|---|---|
| A link in a body, or in the summary or a comment of a review | It names the file |
| A comment in the review of a change | Its anchor is in the file, or its `intended_path` is the file and exists at the `head` |

Another comment in the review of a change is about the whole change. It is found by asking for the commit, `src@<sha>`, and never for one of the files the change touches. If a comment names a plan document in its `document` field, it is about that document only.

A comment in the review of a plan document is not about code, though a link in it is found.

## Revisions

Without `@<rev>`, entries of every revision are listed. With it, only those made at that very commit are. A branch or tag stands for the commit it names now.

| Entry | Its revision |
|---|---|
| A link | The one after its `@`, else the `commit` of the phase or task that holds it |
| A comment | The `head` of its review |

A link with neither has no revision, and `@<rev>` leaves it out.

## Lines and headings

| Asked for | Entry on the file | Entry on lines | Entry on a heading |
|---|---|---|---|
| The file | Listed | Listed | Listed |
| `#L<a>-L<b>` | Listed | If the lines overlap | If its section overlaps the lines |
| `#<heading>` | Listed | If the lines overlap the section | If it is the same heading |

Line numbers are compared as they were written, and are never adapted to a later revision. So the answer is exact with `@<rev>`, and may be off without it.

A section is that of the entry's own revision, or of the checkout's `HEAD` if it has none. If that revision cannot be read, the entry is listed. A heading does not include the links to headings inside its section.

## JSON

`--format json` prints an array, sorted by document and then by place.

| Key | When | Holds |
|---|---|---|
| `document`, `kind` | Always | The document with the entry, as `rdm backlinks` takes it, and its kind |
| `slug`, or `roadmap` and `stem`, or `id` and `comment` | By kind | The parts of that name. `comment` is `null` for the review itself |
| `found_in` | Always | `body`, `field` or `anchor` |
| `range_start`, `range_end` | With `body` | The place of the link in the body, in bytes |
| `field` | With `field` | `head`, `base` or `applied_commit` |
| `link` | Always | A link to the place, with its revision, that [`rdm link resolve`](link-resolution.md#resolving) takes |
| `level` | Always | `range`, `heading`, `file` or `commit` |
| `path` | Not with `commit` | The file |
| `rev` | If the entry has a revision | The revision |
| `lines` | With `range` | `start` and `end`, equal for one line |
| `heading` | With `heading` | The slug of the heading |
| `reason` | If a comment has no anchor | Its [`anchor_state`](review-comments.md#why-an-anchor-is-missing), or `not-recorded`, or `ineligible` when its path is no file at the `head` |
| `reason_note` | With `ineligible` | Why it is none |
| `unverified` | Always | Whether the source repository could not confirm that the file is in the `head` |

The server gives the same entries at [`/projects/<project>/annotations`](../../rest-api.md#code-location-annotations).

## Empty or refused

When entries match, the file need not exist any longer. They are listed even when the source repository cannot be read, as long as no revision is asked for. Comments are then `unverified`.

When nothing matches, rdm looks whether there is such a file, at `@<rev>` or else at the checkout's `HEAD`. If there is, the answer is empty: `No backlinks found.`, or `[]`. Otherwise the command is refused, and exits with 1:

| Message | Cause |
|---|---|
| `'<path>' does not exist at <sha> in the source repository …` | There is no such file |
| `'<path>' is a directory at <sha> — name a file` | It is a directory or a submodule |
| `'<path>' has no heading '#<heading>' at <sha> …` | The file has no such heading |
| `'<rev>' does not name a commit in the source repository …` | The revision is unknown there |
| `empty revision after '@'` | Nothing follows the `@` |
| `invalid backlinks target '<reference>': …` | The path leaves the repository, or is absolute |
| `no source repository (changes) is attached to this call …` | The source repository cannot be read. Run the command in a checkout of it, or set `source.repo` to a local path |
