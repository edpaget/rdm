# Link resolution

`rdm link resolve`, `rdm link list` and `rdm link check` say what an [`rdm:` link](links.md) points at, and which links of a project are broken. None of them changes a file. A missing target is a result, not an error, so only `rdm link check` fails on one.

## Resolving

`rdm link resolve <link>` reads one link:

```console
$ rdm link resolve rdm:phase/auth/1
Kind: item
Path: projects/demo/roadmaps/auth/design.md
Exists: yes
$ rdm link resolve rdm:task/unknown
Kind: item
Path: projects/demo/tasks/unknown.md
Exists: no
$ rdm link resolve 'rdm:src/docs/login.md#count-failures'
Kind: code
Path: docs/login.md
Heading: count-failures
Web URL: <dir>/code/blob/main/docs/login.md#count-failures
```

| `kind` | Other keys in JSON |
|---|---|
| `item` | `path`, `exists`; for a review also `reviewed` and `comment` |
| `code` | `path`, and when known `rev`, `line` with `end_line` or `heading`, `web_url` |
| `commit` | `rev`, and when known `web_url` |

**Revision.** The revision of a link to a file is the one after its `@`. Without one it is the `commit` of the phase or task that holds the link, when that is set. `rdm link resolve` knows no document, so there it stays empty.

**Web address.** `web_url` is the project's `source.repo` with `/blob/<rev>/<path>` or `/commit/<sha>` added. It is absent without a `source`. If the revision is not known, it has the project's `source.default_branch`, else `main`. On the web pages the link can be followed only when `source.repo` begins with `http://` or `https://`.

**Reviews.** `reviewed` is the target of the review, such as `task/fix-login`. When the link names a comment, `comment` has its `id` and its `resolution`, as `rdm review show --format json` prints it. If there is no such comment, `exists` is `false`.

An archived roadmap and its phases count as missing.

Resolving reads no source code. It does not find out whether a file, a heading or a commit exists.

## Listing

`rdm link list --on <document>` lists the links in the body of a roadmap, phase, task or plan, each as `rdm link resolve` reports it, with the link itself in `uri`. A malformed link is left out.

```console
$ rdm task update fix-login --body 'See [design](rdm:phase/auth/design) and [the code](rdm:src/src/login.rs@fix-limit#L6-L8).' --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm link list --on task/fix-login
Link                                  Kind  Exists  Target
rdm:phase/auth/design                 item  yes     projects/demo/roadmaps/auth/design.md
rdm:src/src/login.rs@fix-limit#L6-L8  code          src/login.rs@fix-limit#L6-L8 …
```

## Checking

`rdm link check` checks the bodies of a project's roadmaps, phases, tasks, plans and runs, and the summaries and comments of its reviews, but not the replies. Archived roadmaps are left out. `--on <document>` checks a single body, and for a roadmap not those of its phases.

Links into the source repository are looked up only when the command runs in a checkout of the project's `source.repo`. Anywhere else the output says that it did not:

```console
$ rdm task update fix-login --body '[gone](rdm:task/gone) [code](rdm:src/src/gone.rs)' --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm link check
project: 2 link(s) checked (1 code link(s), 0 commit link(s)).
## Dangling links
Document        Link           Target
task/fix-login  rdm:task/gone  task/gone
1 problem(s) found.
Note: path verification skipped: not inside a source-repo checkout
# exit 1
$ cd code && rdm link check
project: 2 link(s) checked (1 code link(s), 0 commit link(s)).
## Dangling links
Document        Link           Target
task/fix-login  rdm:task/gone  task/gone
## Missing at revision
Document        Path         Rev
task/fix-login  src/gone.rs  main
2 problem(s) found.
# exit 1
```

A file is looked up at the revision of its link, else at `source.default_branch`, else at `main`. A directory counts as there, a submodule as missing. A path that begins with `./` or `../` is looked up from the working directory.

A check of a whole project also covers the commits a review records: the `head` and `base` of a [change](review-file.md#targets), and each `applied_commit` of the source repository.

## What fails a check

The command exits with 1 when it finds any of the first four, and with 0 otherwise.

| Finding | In JSON | Fails |
|---|---|---|
| The document, or the comment of a review, does not exist | `dangling` | Yes |
| The link is [malformed](links.md#refusals) | `diagnostics` | Yes |
| The file does not exist at the revision | `missing_at_rev` | Yes |
| The file has no such heading there | `missing_headings` | Yes |
| The commit is not in the checkout | `unresolved_commits` | No |
| The revision of a file is not in the checkout | Not reported | No |

The last two do not fail because a checkout may lack commits that others have. That a line is past the end of its file is not noticed.

Each entry names the `document`, and its place in the body as the bytes `range_start` to `range_end`. A commit that a review records has the `field` instead. JSON output has all five lists, also when empty, and:

| Key | Holds |
|---|---|
| `broken` | Whether the check failed |
| `links_checked` | The number of well-formed links, with the commits that reviews record |
| `code_links_checked`, `commit_links_checked` | How many of them go to files, and to commits |
| `path_verification_skipped` | Why the source repository was not read. Absent when it was |

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `'<link>' is not a valid rdm: link: …` | `rdm link resolve` was given a [malformed link](links.md#refusals) | 1 |
| `document not found: <document>` | `--on` names no document of the project | 1 |
| `invalid review target '<text>' …` | `--on` names something else, such as a review | 1 |
