# Guidance selection

`rdm guidance list` and `rdm guidance show` pick out the [guidance documents](guidance-documents.md) for a stage, a reviewer and the paths that some work touches. `list` prints what each is for, and `show` also its text. Both read one commit of the project's source repository, and change nothing. For where in the code to look for broken rules, see [`rdm guidance units`](sweep-units.md).

```console
$ rdm guidance show --stage implement --path src/login.rs
Revision: <sha>
## Testing (docs/guidance/testing.md)
Kind: practice
Stages: implement, review
Scope: src/
Reviewers: tests
Anchors: TDD-1
### TDD-1 — Write the failing test first
A change of behavior starts with a test that fails without it.
## Threat model (docs/guidance/trust.md)
Kind: premise (trust model)
…
```

## Selecting

| Flag | Selects |
|---|---|
| `--stage <stage>` | Documents for `plan`, `implement` or `review` |
| `--reviewer <reviewer>` | Documents for this [reviewer](guidance-documents.md#reviewers). When it is repeated, for any of them |
| `--path <path>` | Documents that apply to this file or directory. It can be repeated, and is no pattern |
| `--base <rev> --head <rev>` | Documents that apply to a file that differs between the two. A renamed file counts with both names |
| `--on <item>` | Documents that apply to a file named in the text of the item: `roadmap/<roadmap>`, `phase/<roadmap>/<phase>`, `task/<task>` or `plan/<plan>` |

A document has to match the stage, the reviewers and the paths. A flag that is left out does not filter. The paths of the last three flags are taken together, and a document without a `scope` applies to all of them. If they name no path at all, as when the text of an item mentions none, the documents without a `scope` are left.

A path need not exist, since a planner asks about files that are still to be written. A directory stands for the files in it at the revision that is read. One that is not there yet is written with a `/` at the end.

An item names a file:

- in an [`rdm:src/<path>` link](../plan-data/links.md), whether or not the file exists;
- in inline code that is the path of a file or directory at the revision read, also with lines, as in `` `src/login.rs:3-6` ``.

Code blocks do not count.

## Which revision is read

The first of these that is given:

1. `--at <rev>`, or the revision that the review of `--at-review <review>` was judged by;
2. `--base <rev>`, so that a change cannot rewrite the rules it is judged by;
3. the [default branch](../plan-data/configuration.md#keys) of the project.

Uncommitted changes are not read. The output names the full id of the commit, and a review [records it](change-reviews.md#recorded-guidance).

`--at-review` is for a [follow-up](follow-ups.md). With its own `--base` and `--head`, it gets the documents for its own files, in the text that the earlier review was judged by. A review that recorded no guidance passes the question on to the review it follows. The first of the chain then answers with its own base. If it has none, as a review of a document, the rules above go on with the next.

The source repository is found as for [a review of a change](source-repository.md#where-rdm-looks).

## Output

With `--format json`:

```console
$ rdm guidance list --reviewer tests --path src --format json | jq '.documents |= .[:1]'
{
  "documents": [
    {
      "anchors": [
        {
          "id": "TDD-1",
          "title": "Write the failing test first"
        }
      ],
      "kind": "practice",
      "path": "docs/guidance/testing.md",
      "reviewers": [
        "tests"
      ],
      "scope": [
        "src/"
      ],
      "stages": [
        "implement",
        "review"
      ],
      "title": "Testing",
      "trust_model": false
    }
  ],
  "fallback": false,
  "location": "docs/guidance/*.md",
  "revision": "<sha>"
}
```

| Key | Holds |
|---|---|
| `documents` | The documents, in the order of their paths |
| `scope` | `null` for the whole repository |
| `trust_model` | Whether it is the project's [trust model](guidance-documents.md#trust-model). `list` and `show` print `premise (trust model)` as the kind of one |
| `reviewers` | The reviewers it goes to, also when the document names none |
| `body` | The text after the frontmatter. In the output of `show` |
| `fallback` | Whether [another file](guidance-documents.md#without-guidance-documents) stands in for guidance documents. Its `body` is the whole file |
| `location` | The value of `guidance.documents` |

Warnings go to stderr. Extensions can call the same as the operations `guidance.list` and `guidance.show`.

## Errors

The command prints the message and exits with 1. An extension that calls the operation gets the code.

| Code | Message | Cause |
|---|---|---|
| `guidance.project-not-found` | `project not found: <project> …` | The plan repo has no such project |
| `guidance.no-source-repo` | `guidance is read from the project's source repository, and there is none to read: …` | [No source repository](source-repository.md#refusals) was found |
| `guidance.revision-missing` | `` … `<rev>` is not in <dir> … `` | The source repository does not have the revision. The message says which one it is. Over the server also when [nothing leads to the commit](../server/source-revisions.md#what-a-client-may-name), as when the review of `--at-review` recorded one that was rebased away. At the command line such a commit is read |
| `guidance.range-unavailable` | `` the files changed between `base` and `head` cannot be listed here … `` | A range where files cannot be compared, such as over HTTP |
| `guidance.invalid-document` | `the project's guidance is invalid: …` | A file [breaks a rule](guidance-documents.md#refusals) for guidance documents |
| `guidance.invalid-location` | `` `guidance.documents` is `<pattern>`, which is not a valid glob … `` | The key has a malformed pattern |
| `guidance.invalid-config-value` | `invalid value '<pattern>' for 'guidance.documents' …` | The key has a pattern that can match nothing |
| `guidance.invalid-path` | `` `<path>` … write a path from the source repository's root `` | A `--path` is empty or absolute, or has an empty, `.` or `..` part. `./` at its start is dropped |
| `guidance.review-not-found` | `` the project has no review `<review>` … `` | `--at-review` names no review |
| `guidance.invalid-item` | `` `change/<rev>` is a change … `` | `--on` names a change, which `--base` and `--head` are for |

An `--on` that is no reference, or names an item that does not exist, is an error too. An unknown stage or reviewer, `--base` without `--head` or the other way round, and `--at` with `--at-review` exit with 2.
