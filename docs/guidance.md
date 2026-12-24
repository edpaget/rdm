# Guidance documents

Guidance is what a project tells the agents that plan, implement and review its work: its architecture rules, its practices, the facts a reviewer must accept. It lives in the project's **source repository**, beside the code it is about, as markdown files. `rdm guidance list` and `rdm guidance show` pick out the documents that apply to a stage, a reviewer and a set of paths.

```bash
rdm guidance list --project web                                    # every document, with what each is for
rdm guidance show --stage plan --on task/fix-login --project web   # what a planner of this task should read
rdm guidance show --stage review --reviewer tests \
    --base "$BASE" --head "$HEAD" --project web                    # what the tests reviewer of a change should read
```

## Starting a project's guidance

```bash
rdm agent-config --guidance --project web --out ~/src/web
```

This writes two documents into the source repository at `--out`, for the project to edit and commit:

| File | Kind | Holds |
|---|---|---|
| `practices.md` | `practice` | Two common rules about how work is done, each under an [anchor](#anchors) |
| `threat-model.md` | `premise` | Who is trusted: plan-repo writers are, outside contributors to the source repository are not |

They go in the directory [`guidance.documents`](#where-documents-are) names for the project, `docs/guidance/` by default, so `rules/**/*.md` puts them in `rules/`. A glob that names no one directory, such as `docs/*/rules.md`, is refused, because rdm cannot tell where a new document would go. A file that already exists is never overwritten: the command says it kept it, and still writes the other.

**Move your existing rules too.** Once one document exists at the location, `rdm guidance` no longer hands out the project's `docs/principles.md`, `CLAUDE.md` or `AGENTS.md` ([Without guidance documents](#without-guidance-documents)), so rules that live there must be moved into guidance documents.

## Writing a document

A document is a markdown file at the project's guidance location, `docs/guidance/*.md` unless [configured otherwise](#where-documents-are):

```markdown
---
title: Testing
kind: practice
stages: [implement, review]
scope: ["rdm-*/**", "scripts/"]
reviewers: [tests]
---

### TDD-1 — Write the failing test first

A change of behaviour starts with a test that fails without it.
```

| Key | Required | Value |
|---|---|---|
| `title` | yes | The document's title |
| `kind` | yes | `architecture` (rules about the system's structure), `practice` (rules about how work is done) or `premise` (facts a reader must accept) |
| `stages` | yes | When it applies: any of `plan`, `implement`, `review` |
| `scope` | no | [Globs](#scopes) of the source paths it applies to. Omitted: the whole repository |
| `reviewers` | no | The [reviewers](#reviewers) it is routed to. Omitted: `architecture` and `architectural-fit` for an `architecture` or `practice` document, every reviewer for a `premise` |

An empty list is refused, because the document would never apply: omit the key instead. A key rdm does not know is ignored with a warning.

### Reviewers

| Review | Keys |
|---|---|
| code | `ac`, `correctness`, `tests`, `architecture`, `api-docs`, `changelog`, `security` |
| plan | `scope`, `specification`, `acceptance-criteria`, `intent-alignment`, `code-change`, `confirmation`, `architectural-fit` |

The follow-up reviewer of a code review has no key: it takes every document of the `review` stage that applies to the paths, which is the command with no `--reviewer`.

The review workflow hands every reviewer its command, and each refuter one that names no reviewer. When a `premise` removes a finding's basis, the finding names the premise by document and anchor, is still reported, and does not block the work. In a code review a confirmed breach of a rule blocks the work when the rule's document is of kind `architecture`; when it is of kind `practice`, the breach is recorded as advice. In a plan review a confirmed breach of any rule sends the plan back, and a breach of an `architecture` rule goes to a person when the previous round confirmed it too or the planner disputes it.

### Anchors

A level-3 heading of the form `### <ID> — <title>` names a rule, so that a review can cite it. The ID is upper-case words joined by `-` and ending in a number with no leading zero (`TDD-1`, `API-DOCS-12`), and an em dash with a space on each side separates it from the title.

An ID names one rule in the whole project: using it twice, in one document or in two, is refused. A heading that looks like an attempt at an anchor and is not one (`### TDD-1: Title`, `### tdd-1 — Title`, the right text at another level) is reported as a warning. A heading inside a code block is neither.

### Scopes

A scope pattern matches a whole path from the repository root, case-sensitively. Files whose names start with `.` are matched like any other.

| Pattern | Matches |
|---|---|
| `src/*.rs` | The `.rs` files directly in `src`: `*` and `?` do not cross `/` |
| `src/**` | Everything beneath `src` |
| `**/*.md` | Every `.md` file, at any depth |
| `editors/emacs/` | Everything beneath `editors/emacs`, as `editors/emacs/**` |
| `src/[ab].rs`, `{src,docs}/**` | One of the characters; one of the alternatives |
| `src/lib.rs` | That path only |

A pattern with no wildcard matches one path, so `src` matches nothing beneath the directory `src`. When it names a directory at the revision read, a warning says to write `src/`. A pattern that could never match is refused: one that is not a valid glob, starts with `/` or `!`, or has an empty, `.` or `..` segment.

## Selecting

| Flag | Selects |
|---|---|
| `--stage <plan\|implement\|review>` | Documents for this stage |
| `--reviewer <key>` (repeatable) | Documents routed to this reviewer, or to any of them when several are given |
| `--path <path>` (repeatable) | Documents that apply to this source path, a file or a directory. It need not exist, and it is not a glob |
| `--base <rev> --head <rev>` | Documents that apply to a path that differs between the two revisions; a renamed file counts at both its paths |
| `--on <item>` | Documents that apply to a source path the item's own body cites. The item is `roadmap/<slug>`, `phase/<roadmap>/<stem-or-number>`, `task/<slug>` or `plan/<slug>` |
| `--at <rev>`, `--at-review <review-id>` | Nothing: they say [which revision](#which-revision-is-read) to read, and are not used together |

A flag that is left out does not filter. The paths of `--path`, the range and `--on` are taken together, and a document without a scope applies to all of them. When a path source is given and yields no path, such as an item that cites none, only the documents without a scope apply.

A directory stands for everything beneath it, so `--path src` selects a document scoped to `src/server/**`. So does a path written with a trailing `/`, whether or not it exists.

An item cites:

- the path of each `rdm:src/<path>` link, whether or not the file exists yet;
- each inline code span that names a file or directory of the repository at the revision read, such as `` `src/lib.rs` `` or `` `src/lib.rs:12-40` ``. Any other inline code is ignored, and so are code blocks.

## Which revision is read

Documents are read from one commit of the source repository, never from the working tree:

1. `--at <rev>`, or the revision the review `--at-review <review-id>` names was judged by, when given;
2. else `--base`, so that a change is judged by the rules in force before it and cannot rewrite them;
3. else the head of the project's default branch: its own `source.default_branch`, then the `default_branch` config key, then `main`.

The output's `revision` is that commit's full SHA, which a review [records](change-reviews.md#recorded-guidance---guidance). A follow-up review of the same work passes the id of the review it follows as `--at-review`, with its own `--base` and `--head`: the changed paths are its own, and the text is what the review it follows was judged by, whatever the branch has done to those documents since.

A review that recorded no guidance passes the question on to the review it follows, and the first of the chain, when it recorded none either, answers with its own base. A review that has neither, such as one of a plan document from before guidance was recorded, does not decide the revision: the next rule of the list applies.

The source repository is the one rdm resolves for the project everywhere else: the checkout the command runs in when it is the project's source, else the project's configured local `source.repo`.

The dispatch skill has its planner and implementer pass the base of the item's change as `--at`, so they work from the text their reviewers will judge by. The roadmap skill and the Codex skills read the default branch.

## Where documents are

The `guidance.documents` key of `rdm.toml` is one glob, in the [scope syntax](#scopes), from the source repository's root. It is `docs/guidance/*.md` when unset, and can be set for the whole plan repo or for one project:

```bash
rdm config set guidance.documents "rules/**/*.md" --project web
```

Every file the glob matches must be a guidance document. All of them are checked before any filter applies, so an invalid one fails both commands even when the filters would not have picked it. A symlink is followed inside the repository, and one that leads to no file there is refused.

## Without guidance documents

When no file is at the guidance location, the first of `docs/principles.md`, `CLAUDE.md` and `AGENTS.md` that the revision holds is used as the one document: a `practice` for every stage and reviewer, with no scope and no anchors, its whole text as the body. The output says so. When there is none of them, the result is empty and the command succeeds.

This never happens because the filters removed every document: that is an ordinary empty result.

## Output

`rdm guidance list` prints the revision and a table; `rdm guidance show` prints the revision and each document's fields and text. With `--format json` both print:

```json
{
  "revision": "0123456789abcdef0123456789abcdef01234567",
  "location": "docs/guidance/*.md",
  "fallback": false,
  "documents": [
    {
      "path": "docs/guidance/testing.md",
      "title": "Testing",
      "kind": "practice",
      "stages": ["implement", "review"],
      "scope": ["rdm-*/**", "scripts/"],
      "reviewers": ["tests"],
      "anchors": [{ "id": "TDD-1", "title": "Write the failing test first" }]
    }
  ]
}
```

`documents` is in path order. `scope` is `null` for a document that applies to the whole repository, and `reviewers` always lists the reviewers in full. `show` adds `body` to each document: the text after the frontmatter, or the whole file for the project instructions file used in place of guidance. Warnings go to stderr.

The operations behind the commands are `guidance.list` and `guidance.show`, of the built-in `guidance` extension (`rdm-ext-guidance`, cargo feature `ext-guidance`).

## Errors

Exit status 2 is a usage error: an unknown `--stage` or `--reviewer`, `--base` without `--head`, or `--at` with `--at-review`. Every other refusal exits 1:

| Code | Cause |
|---|---|
| `guidance.project-not-found` | The plan repo has no such project |
| `guidance.no-source-repo` | The project has no source repository on this machine, or this rdm is built without `git` |
| `guidance.range-unavailable` | `base` and `head` were given where the changed files cannot be listed, as over `rdm serve`; name the files with `paths` and the revision with `at` |
| `guidance.revision-missing` | The source repository does not hold the revision; the message says which one |
| `guidance.revision-unreachable` | Only from a server: no branch or tag leads to the revision, such as a stash, or to the one the `at_review` review recorded. Create a branch at it, or name another. At the command line such a commit is read |
| `guidance.invalid-document` | One or more files at the guidance location are not valid documents; every problem is listed, with its file |
| `guidance.invalid-location` | `guidance.documents` is not a valid glob |
| `guidance.invalid-config-value` | `guidance.documents` was edited to a value that could match nothing |
| `guidance.invalid-path` | A `--path` that is empty, absolute, or has an empty, `.` or `..` segment |
| `guidance.review-not-found` | `--at-review` names no review of the project |
| `guidance.invalid-input` | `--on` is not an item reference |
| `guidance.invalid-item` | `--on` names a change; pass its range as `--base` and `--head` |

An item `--on` names that does not exist is reported as the command that shows it reports it.
