# Sweep units

`rdm guidance units` says where to look first for broken rules. It pairs each rule of the project's [guidance documents](guidance-documents.md) with each module that its document covers, and ranks these units by how often the module changes and how large it is. It reads one commit of the source repository, and changes nothing.

```console
$ mkdir code/src/net && printf 'fn get() {}\nfn put() {}\n' > code/src/net/http.rs
$ git -C code add . && git -C code commit -q -m "Add requests"
$ echo '// Counts wrong passwords.' >> code/src/login.rs && git -C code commit -q -a -m "Say what it counts"
$ rdm guidance units --depth 2
Revision: <sha>
Window: 180 days
Units: 2
Rank  Rule   Document                  Module   Part  Files  Commits  Lines  Score
1     TDD-1  docs/guidance/testing.md  src      1/1   1      2        8      16
2     TDD-1  docs/guidance/testing.md  src/net  1/1   1      1        2      2
```

| Flag | Meaning |
|---|---|
| `--rule <rule>` | Only this rule, by its [anchor](guidance-documents.md#anchors), written exactly so. It can be repeated |
| `--top <n>` | Only the first units. Without it, all |
| `--spread` | With `--top`, [units of different modules and rules](#spreading-the-units) instead of the first |
| `--max-lines <n>` | Cut each module into [parts](#parts-of-a-module) of so many lines. Without it, none is cut |
| `--depth <n>` | How many directories name [a module](#which-files-and-modules). Without it, 1 |
| `--days <n>` | How many days [commits count](#the-score). Without it, 180 |
| `--at <rev>` | The commit to read. Without it, the [default branch](guidance-selection.md#which-revision-is-read) of the project |

## Which rules

The anchors of the documents of the kind `architecture` or `practice` whose `stages` include `review`. A premise states a fact, and there is nothing to look for.

Two sorts of rule get no unit, and are named with the reason:

- `no-scope`: the document has no `scope`, so the rule would be looked for in every module. `--rule` asks for such a rule, and its units are then all modules of the repository.
- `no-file`: the `scope` matches no file.

A document may say in its text that a rule holds only for new and changed code. The units do not know that, and have the rule all the same. So whoever looks for violations reads the document first, and leaves the rule alone where [it does not reach](../lane/old-violations.md#how-far-a-rule-reaches).

A project without guidance documents has no units: [the file that stands in](guidance-documents.md#without-guidance-documents) names no rules.

## Which files and modules

A unit has the files of one module that the `scope` of the document matches. Symbolic links are left out, since the file they lead to has its own path. Submodules are left out too, since their files are in another repository.

The module of a file is its first directory, or with `--depth <n>` its first `n` directories. A file that is less deep belongs to the directory it is in. A file at the root belongs to the module `.`. So each file is in one unit of a rule, at any depth.

## Parts of a module

One agent cannot read a large module. `--max-lines <n>` cuts the files of a unit into parts, and each part is a unit of its own, with its own commits, lines and score:

- The files are put in the order to read them: by their own score, their commits times their lines, the highest first, and then by path.
- A part takes files in that order while it has at most `n` lines and at most 100 files. The next file starts a new part.
- A file longer than `n` lines is a part by itself, since a file is never cut.

Each file is still in one unit of a rule. `part` and `parts` say which one it is. Without the flag, every unit is part 1 of 1, however large, and has its files in path order.

## The score

The score is the number of commits times the number of lines:

- **Commits** are those that changed at least one file of the unit. They count from the commit that is read back to `--days` days before it, by [the rules for such a history](../extensions/repository-requests.md#the-commits-before-a-revision). The day on which the command is run makes no difference. The history of a renamed file begins with its new name.
- **Lines** are those of all files of the unit. A last line without a line break counts. A binary file, one with a NUL among its first 8000 bytes, has none.

A unit without lines or commits has the score 0, and is listed at the end.

## The order

The highest score comes first. Units with one score are in the order of their modules, then of their documents, both by the bytes of the path, and then of the rules in the document. Rules of one document share their files, so within a module they stand together.

Parts of one module with the same score are in their own order, before that of the rules.

One commit and the same flags give the same list on every machine. Only a shallow clone can differ, where a commit [has a wrong date](../extensions/repository-requests.md#the-commits-before-a-revision). The output names the commit, and `--at` with it gives the list again after newer commits.

## Spreading the units

The rules of one document tie, so the first units are often all in one module. With `--spread`, `--top <n>` goes over the modules instead, in the order of their best unit, round after round. From each it takes the unit whose rule was taken least so far, and of those the one with the best rank. It stops when it has `n`, or all there are.

This changes only which units are listed. They still come by `rank`, which stays their place among all units, so numbers are missing in between. Without `--top` the flag changes nothing.

## Output

With `--format json`:

```console
$ rdm guidance units --depth 2 --top 1 --format json
{
  "days": 180,
  "depth": 2,
  "fallback": false,
  "left_out": [],
  "location": "docs/guidance/*.md",
  "max_lines": null,
  "revision": "<sha>",
  "spread": false,
  "total": 2,
  "units": [
    {
      "commits": 2,
      "document": {
        "kind": "practice",
        "path": "docs/guidance/testing.md",
        "title": "Testing"
      },
      "files": [
        "src/login.rs"
      ],
      "lines": 8,
      "module": "src",
      "part": 1,
      "parts": 1,
      "rank": 1,
      "rule": {
        "id": "TDD-1",
        "title": "Write the failing test first"
      },
      "score": 16
    }
  ]
}
```

| Key | Holds |
|---|---|
| `units` | The units, by `rank` |
| `total` | How many there are, with those that `--top` left out |
| `max_lines` | The value of `--max-lines`, or null |
| `spread` | Whether `--spread` was given |
| `left_out` | The rules without a unit, each with `rule`, `document` and `reason` |
| `revision`, `location`, `fallback` | As for [`rdm guidance list`](guidance-selection.md#output) |

The JSON has paths as they are. The other formats write out control characters, and those that change the direction of text, as an escape such as `\u{1b}`. Warnings go to stderr. Extensions can call the same as the operation `guidance.units`.

Over a server, whoever may read [gets the names of the files](../server/operation-policy.md#source-repositories) and how many lines and commits they have. How long an answer takes is not limited: every file that a rule covers is read, and the names that the commits of the window changed are held in memory. A client chooses the window.

## Errors

The errors of [`rdm guidance list`](guidance-selection.md#errors) for the project, the source repository, `--at` and the documents are the same here. The command prints the message and exits with 1.

| Code | Message | Cause |
|---|---|---|
| `guidance.rule-not-found` | `` no guidance document has the rule `<rule>` … `` | A `--rule` is no anchor of a document |
| `guidance.rule-not-swept` | `` `<rule>` in <document> is a premise … ``, `` `<rule>` is in <document>, whose `stages` do not include `review` … `` | A `--rule` is [none to look for](#which-rules) |
| `guidance.history-incomplete` | `the source repository is a shallow clone and lacks some of the commits …` | A commit in the window was made on one that the clone does not have. `git fetch --unshallow` gets the rest. A smaller `--days` does without if the clone reaches back more than a day. One of `--depth 1` has only the commit that is read, so there no `--days` helps |

`--top`, `--max-lines`, `--depth` and `--days` of 0 are errors too, such as `--top: expected at least 1, found 0`.
