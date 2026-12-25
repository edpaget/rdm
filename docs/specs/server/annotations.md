# Annotations

Lists what the plan repo says about a file, some lines, a heading or a commit of the source code: links in documents, and comments of reviews. [Code annotations](../plan-data/code-annotations.md) has what is found and what an entry holds.

## Route

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/projects/{project}/annotations` | read | Lists the entries for `?target=` |

`target` is what [`rdm backlinks`](../plan-data/backlinks.md) takes for source code: `src/` and the path in the repository, with `@<rev>` and `#L<a>-L<b>` or `#<heading>` after it, or `src@<sha>`. `rdm:` can stand before it. Encode `#` as `%23`.

A document's page leads here from each link to source code. The target has the revision of that link, or else the `commit` of the phase or task it is in, if there is one. An answer in HAL has the same links as `rdm:annotations`.

## Answer

| Key | Value |
|---|---|
| `target` | The target, without `rdm:` |
| `_embedded.annotations` | The [entries](../plan-data/code-annotations.md#json) |
| `source_verification_skipped` | Why the source repository was not read. Then there are no `annotations` |

HAL has the link `rdm:backlink` to each document with an entry.

The page lists the entries with path and revision, the kind of place, where the link or comment stands, and why a comment has no exact place. For a target with a revision or lines it links to the wider ones. It shows no source code, and does not link to it, since the server only reads a local directory. The [tour](tour.md) shows the code of a change.

## Without a source repository

If the server [cannot read the source repository](item-fields.md#which-source-repository-is-read), the answer is still 200, but without the list. The page says why.

```console
$ curl -s 'http://127.0.0.1:8400/projects/demo/annotations?target=src/src/login.rs' -H 'Accept: application/json'
{"source_verification_skipped":"this server does not resolve change-review anchors — project 'demo' configures no local source repo …","target":"src/src/login.rs"}
```

## Refusals

| Status | Message | Cause |
|---|---|---|
| 400 | `target query parameter is required: …` | It is missing or empty |
| 400 | `invalid backlinks target '<target>': …` | It is no place in source code, or is written wrongly |
| 400 | `invalid change revision "<rev>": …` | The revision has [a form that a client may not use](source-revisions.md#what-a-client-may-name) |
| 400 | `'<path>' is a directory …` | It is a directory or a submodule |
| 404 | `'<rev>' does not name a commit in the source repository …` | The revision is not there, or no branch or tag leads to it. So a link to a commit that was rebased away gets this answer |
| 404 | `'<path>' does not exist at <sha> …`, `'<path>' has no heading '#<heading>' …` | [Nothing was found](../plan-data/code-annotations.md#empty-or-refused), and there is no such file or heading |
| 404 | `project not found: <project> …` | There is none |
