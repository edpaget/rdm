# Citations

A code comment can cite a section of a document in the same repository, to say that the code below it does what the section says. The document names no code, so it stays right when the code moves. [`rdm citation`](citation-lookup.md) finds the code of a section and the sections of a file, and [`rdm tour`](tours.md) shows a change in the order of the sections it cites.

## Writing a citation

A citation is the path of the document from the root of the repository, `#`, and the heading, in any comment:

```rust
impl Login {
    // docs/login.md#refuse-a-locked-account
    // Checked before the password, so the answer does not depend on it.
    fn refuse(&self) -> bool {
```

The heading is written as [in a link](links.md#headings), and compared exactly: `#Refuse-A-Locked-Account` names no heading.

These are not citations:

- a path without a heading;
- a path that [is no document](#which-documents-can-be-cited);
- a path with a `:` in it, such as a web address or an `rdm:src/…` link;
- a path that begins with `/` or `./`, or has a `..` in it;
- a path in a string literal, or anywhere in a markdown file;
- a citation split over two lines.

### Its text

A citation has a text, which says how the code does what the section asks for.

- When only punctuation comes before the citation on its line, the text is what follows: the rest of the line and the next lines, up to an empty line or a line that begins with another citation. Empty lines directly after the citation are skipped.
- When words come before it, as in `// Refuses a locked account (docs/login.md#refuse-a-locked-account).`, the text is the whole paragraph.
- Citations with nothing between them share the text after the last one.

After 4000 characters, not counting line ends, the text is cut and ends with `…`.

## What a comment covers

A citation is about the code its comment covers:

| The comment | Covers |
|---|---|
| Directly above an item, or above its attributes | That item |
| After code on the same line | The innermost item that code is in |
| A Rust `//!` comment | The module it documents, or the file |
| Anywhere else, such as in the body of a function or above an empty line | The innermost item around it, else the file |

In Rust an item is a function, struct, enum, enum variant, union, field, trait, impl, type alias, constant, static, module, macro definition, or a macro call outside a function. Its name includes what it is in, such as `Login::refuse`. Its lines include the comments and attributes that belong to it.

## Which files are read

rdm reads one commit of the project's source repository, and never uncommitted changes. That is `HEAD`, or the revision that was asked for. A named revision has to be in the history of `HEAD`, a branch, a remote-tracking branch or a tag, so that nothing is shown that was not meant to be shared, such as a stash. A server answers for such a commit [as if it were not there](../server/source-revisions.md#what-a-client-may-name).

The repository is the checkout the command runs in, when it belongs to the project's `source.repo`, else that repository itself when it is a local path. In a worktree, `HEAD` is that of the worktree.

Every file of the commit is searched, except markdown files, symbolic links and submodules. A file that cannot be searched is counted with a reason, and never reported as one without citations:

| Reason | Meaning |
|---|---|
| `no-language` | rdm does not know the language of its extension. It knows Rust, `.rs` |
| `not-text` | It is not UTF-8 |
| `name-not-text` | Its name is not UTF-8, or reads like that of another file whose name is not |
| `too-large` | It is over 1 MiB |
| `too-complex` | It takes too many steps to parse |
| `too-many-citations` | Its citations, with their texts and the names of the code they cover, come to over 1 MiB |

The last three are given only for a file that may hold a citation. What a file may take to parse is a number of steps for its size and not a time, so every machine gives the same answer. Ordinary code takes less than a fifth of it.

A file with a syntax error is searched, and listed with the first line that was not understood. Its citations may be missing or placed at the wrong item.

## Which documents can be cited

The key [`citations.documents`](configuration.md#keys) is a glob from the root of the source repository, in the [syntax of guidance scopes](../review/guidance-documents.md#scopes). Its default is `docs/**/*.md`. The `.md` and `.markdown` files it matches can be cited.

`rdm config set citations.documents "specs/**/*.md" --project <project>` sets it for one project.

## What is not judged

rdm does not say whether the code does what the section asks for, or whether a section should be cited. A citation of a document or heading that does not exist is [broken](citation-lookup.md#commands). It is listed, and makes no command fail.
