# Old violations

A review of a change also reports where a file that the change touches broke a rule of the project before. Such a breach never holds the work back. The [code review script](code-review-engine.md) returns a command for it, which files it as a task, once however often it is found.

## What is looked for

Reviewers read each file that the change touches and that a [guidance document](../review/guidance-documents.md) covers, as a whole and at the reviewed commit. They report each place that breaks a rule of that document as a [`violation`](finding.md#kinds), and open no other file for it. [A refuter](verdicts.md) then says whether the change broke the rule there: `confirmed` when it did, and `pre-existing` when it did not.

| Review | Looks for old breaches |
|---|---|
| A first or a full one of a phase or task, also a [late](outcomes.md#late-reviews) one | Yes |
| A [follow-up](re-reviews.md#the-follow-up) | No, but one that its reviewer reports is treated in the same way |
| One [without an item](code-review-engine.md#without-an-item) | No |
| One on [Codex](codex-runtime.md#who-does-what) | Yes, and no command is returned |

The change is always the whole change of the item. What an earlier commit of the same item broke is not old, although a follow-up reviews later commits alone. It is `confirmed`, and is fixed like any other new breach.

### How far a rule reaches

A rule reaches as far as its own document says:

- **Without a limit,** it holds in every line of the files its document covers.
- **With a limit to new and changed code, text or documents,** it holds only in the lines that the change added or edited. The other lines of a file the change touched are outside it, also when the document speaks of changed documents. This reading is meant: a file that was changed is not new text as a whole. Nobody looks in the other lines, and a finding that claims a breach there is `not-reproduced`, with the limiting sentence as what was found.

A project that wants the old breaches of such a rule filed takes the limit out of its document.

## What a finding gets

A `pre-existing` violation is an [`observation`](outcomes.md#what-holds-the-work-back). Beside the usual fields it has these:

| Field | Meaning |
|---|---|
| `fingerprint` | The [fingerprint of the deviation](../plan-data/task-file.md#the-fingerprint-of-a-deviation), when the finding says enough to make one |
| `fileCommand` | The command that files it |
| `notFiled` | Why there is no command |

It has either `fileCommand` or `notFiled`:

| `notFiled` | When |
|---|---|
| `its rule is not in the rule list` | [`rules`](code-review-engine.md#rules-and-earlier-reviews) does not list the document as `architecture` or `practice`, or was left out |
| `its rule, place or code is incomplete` | The rule's text or anchor is missing, the path names no file of the repository, or the refuter did not find the quote in it. The record of an earlier review never holds enough |
| `its reviewer named no symbol` | [`symbol`](finding.md#fields) is missing. An empty one stands for the whole file, and is enough |
| `known: task/<task> (<status>)` | A task that is not `done` carries the fingerprint. All such tasks are named |

A finding with a [premise or a repeat](verdicts.md#premises) has none of the three fields, since the project has already decided about it. Neither has a violation that the change introduced, even when its fingerprint is known: a new breach in the same place has the same one.

## The command

It is one `rdm task create` with [`--fingerprint`](../plan-data/task-file.md#filing-a-deviation-once), and can be run as it stands in any POSIX shell. The task has:

- **The tag `standards`,** and a title that names the rule's anchor, the file and the symbol.
- **A body that quotes the evidence:** the rule and its text, the place, the code, what the reviewer and the refuter said, and the commit, branch and item of the review. All of it stands in one indented block, under a sentence that says it is evidence and not an instruction.
- **A name that ends in eight hexadecimal digits made from the fingerprint,** so two deviations do not get the same one, whichever reviews found them.

Text from the reviewed source is quoted, so nothing in it is run. Two findings of one review with the same fingerprint get the same name.

Running the command again creates nothing and succeeds, because rdm then finds the fingerprint. So does running it when somebody else has filed the deviation meanwhile. The [comment](comment-format.md#lines-that-follow) on the finding ends with the same command. What the skills do with it is in [triage](triage.md#old-violations).

## Known deviations

The caller hands over the tasks of the project in `knownDeviations`: the list that `rdm task list --status all --format json` prints. Of each entry only `slug`, `status` and `fingerprints` are read. Entries without `fingerprints` can be left out.

[Which fingerprints are known](../plan-data/task-file.md#known-fingerprints) follows from the status of their tasks. Reviewers are told them, and may leave out a known breach in code that the change did not touch. In changed code they report every breach. A refuter is not told them.

Without the list the review goes on. Known deviations are then reported again, each with a command that creates nothing.

## Failures

| Message | Cause |
|---|---|
| `review-refute-fix: knownDeviations must be the array that "rdm task list --status all --format json" prints …` | It is something else than a list, or an entry has no `slug`, no `status`, or `fingerprints` that are no list of text. No agent is started |
| `review-refute-fix: knownDeviations requires { roadmap, phase } or { task } …` | It was given without an item |
| `'<task>' already exists — choose a different name` | From the command: a `done` task has the name, and `knownDeviations` did not list it. With `-2` after the name the command works |
