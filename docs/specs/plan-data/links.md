# Links

An `rdm:` link names a plan document, or a place in the project's source code. It is written as a markdown link, `[the design](rdm:phase/auth/design)`, in the body of any document but `project.md`, and in the summary and comments of a review. Every command and page of rdm reads the same forms.

## Forms

| Form | Names |
|---|---|
| `rdm:roadmap/<roadmap>` | A roadmap |
| `rdm:phase/<roadmap>/<phase>` | A phase, by its stem or its number. See [phase identity](phase-identity.md#resolving-an-identifier) |
| `rdm:task/<task>` | A task |
| `rdm:plan/<plan>` | An implementation plan |
| `rdm:review/<id>` | A review |
| `rdm:review/<id>#c<n>` | One [comment of a review](#parts) |
| `rdm:run/<id>` | A run |
| `rdm:src@<sha>` | A commit of the source repository |
| `rdm:src/<path>` | A file or directory of the source repository |

A link names a document of the same project. An extension that stores documents of its own adds the form `rdm:<kind>/<id>` for them.

A link in code, whether inline or in a block, is not read, and neither is the address of an image. A bare `rdm:task/fix-login` in running text is not a link either: write `<rdm:task/fix-login>` or give it a text.

## Source links

A link to a file can say at which revision, and which lines:

| Form | Names |
|---|---|
| `rdm:src/<path>@<rev>` | The file at a commit, branch or tag |
| `rdm:src/<path>@<rev>#L<n>` | One line of it |
| `rdm:src/<path>@<rev>#L<n>-L<m>` | A run of lines, both ends included |
| `rdm:src/<path>.md@<rev>#<heading>` | A [heading](#headings) of a markdown file |

`@<rev>` can be left out of each. [Link resolution](link-resolution.md#resolving) says what applies then. Paths begin at the root of the repository.

In `rdm:src@<sha>` the commit is 7 to 64 hexadecimal digits, and rdm keeps it as written. A branch or a tag is refused there, because it moves. To link to its tip, name a file: `rdm:src/<path>@main`.

## Headings

In a file that ends in `.md` or `.markdown`, a fragment that is no line range names a heading by its slug, as on GitHub. The slug is the text of the heading, with:

1. upper-case letters made lower-case;
2. everything dropped but letters, marks, digits, `_`, `-` and spaces;
3. each space made a `-`, so `A & B` is `a--b`;
4. `-1`, `-2` and so on added when a heading repeats an earlier one of the file.

`#L5` is the fifth line, and `#l5` the heading `L5`.

Headings that begin with `#` and underlined ones count, also in quotes and lists. Lines in code blocks and in the frontmatter do not, nor do headings written in HTML. A symbolic link to a markdown file has no headings.

The section of a heading runs to the next heading of the same or a higher level.

## Parts

`#c<n>` names the comment `<n>` of a review. No other plan document has parts: there, a `#` is taken as a character of the name.

## Not a link

`rdm:change/<sha>` is refused. A `change` is what a [review](review-file.md#targets) is about, and not a document. Link to the review, to the commit with `rdm:src@<sha>`, or to a file at it.

## Refusals

`rdm link resolve` reports a malformed link as below and exits with 1. In a document, `rdm link check` lists it among the parse errors, and a page shows its text marked as broken.

| Message | Cause |
|---|---|
| `… is not an rdm: link — missing the rdm: scheme` | It does not begin with `rdm:` |
| `unknown link kind '<kind>' …` | No kind of document has that name. The message lists those there are |
| `invalid item reference … expected phase/<roadmap>/<stem>` | The name has too few or too many parts for its kind |
| `invalid fragment … expected #c<n> …` | A link to a review has a fragment other than `#c1`, `#c2` and so on |
| `… names a change/<sha> review target, not a linkable document …` | It is `rdm:change/…` |
| `… is not a commit link …` | `rdm:src@` is followed by something other than a commit |
| `… puts '#<fragment>' on a commit link …` | Lines and headings need a file |
| `… has an empty src path` | `rdm:src` has neither a commit nor a path |
| `invalid line range …` | The fragment is no line range, and the file is not markdown |
| `line range <n>-<m> … is inverted …` | The last line is before the first |
| `invalid fragment … or a heading as its slug …` | The fragment of a markdown file is neither. The message often gives the slug that was meant |
