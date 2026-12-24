# Each reviewer is an agent of its own

| | |
|---|---|
| **Decided** | 2026-07-31 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/finder-collapse.md` |

## Decision

Each thing a review looks for has a finder agent of its own. The ones that always run are not merged into one agent with several subjects. [Workflow schemas](../workflow-schemas.md#why-the-always-on-sets-are-not-collapsed-into-one-finder-per-mode) applies this to the reviewers rdm has now.

## Why

Every agent pays for its context before it does any work, so one agent with three subjects looked much cheaper. It was measured on plan reviews: 8 documents, twice each, 64 calls of the strongest model, three separate finders against one merged finder. The rule for deciding was written down before the first call.

Findings that a check confirmed as real:

| Subject | Three finders | One merged | Lost |
|---|---|---|---|
| Coherence | 22 | 18 | 18% |
| Fit with the architecture | 15 | 4 | 73% |
| Restraint | 17 | 7 | 59% |
| Of all these, blocking ones | 19 | 10 | 47% |

The merged finder used 55% fewer tokens (762,004 against 1,695,906 for each document and run) and labelled every finding with the right subject. What it reported was as good. It reported far less: it kept to the subject the document invited most, and passed over the others.

A saving in tokens was never enough on its own. The rule required that no subject lose more than one finding and 15 points.

Two of the three subjects measured, coherence and restraint, have since been replaced by others. The measurement is about merging, not about those two.

## Rejected

- **One finder for all plan subjects,** as measured.
- **One finder for all code subjects.** It was not measured. The reviewer of acceptance criteria owes an answer for every criterion, met or not, while the others report only problems.

## What would reopen this

A different design, measured with a rule of its own written down first. Two were named: a finder that must fill a separate section for each subject, or one agent that goes through the subjects one after another.
