# Reviewers

Each reviewer looks for one kind of problem and leaves the others to its neighbours. Which ones run depends on what is reviewed, and the caller can choose.

## Reviewers of a change

| Reviewer | Looks for | Is of use when |
|---|---|---|
| `ac` | Whether the change meets each [acceptance criterion](criteria.md) | Always. [Without it](#choosing-them) a change is not approved |
| `correctness` | Logic errors, edge cases, races, error paths, and errors that do not tell the user what to do | Always |
| `tests` | New logic without a test, and tests that still pass when the code is broken | The change has logic, or should have brought tests |
| `architecture` | Code in the wrong layer, and the four [structural problems](finding.md#kinds) | It spans modules or moves logic |
| `api-docs` | Public items without the documentation the project asks for | It touches a public interface |
| `changelog` | Changes a user can see that the changelog does not have, over all commits together | A user can see it |
| `security` | A way for an attacker to do what they should not, from what they control to its effect | It touches input, paths, processes, secrets, access or the network. [Never without a trust model](#security) |
| `follow-up` | In [the commits since an earlier review](re-reviews.md#the-follow-up): whether each fix does what its reply says, and whether they break something | It runs in a follow-up only, and is the only one there, but for its double on [a second provider](review-pipeline.md#a-second-providers-reviewers) |

## Reviewers of a document

| Reviewer | Looks for | Runs by default on |
|---|---|---|
| `scope` | An item that is several pieces of work, or too small for one | A phase or task |
| `specification` | Whether the document says what will be true when the work is done, without contradicting itself or relying on what does not exist | A roadmap, phase or task |
| `acceptance-criteria` | Whether each [criterion](criteria.md) can be met, and shown to be met | A phase or task |
| `intent-alignment` | Whether every criterion could hold and the roadmap's Intent still not, and work on what the Intent excludes | A phase, when the caller says with [`intentRecorded`](plan-review-engine.md#phases-and-intent) that its roadmap has an `## Intent` section |
| `code-change` | Whether the plan says what will change, fits the code there is, and does not contradict itself | A plan |
| `confirmation` | Whether the plan says how each criterion of the item will be shown, by means that can show it | A plan |
| `architectural-fit` | Steps that break a rule of the project, and the four structural problems | A plan |

An item and a plan for it are judged differently. An item says what will be true, and is not faulted for leaving out how. A plan says what is done to the code, and the wording and size of its item are not its concern.

When the caller names the phases of a roadmap in [`phases`](plan-review-engine.md#phases-and-intent), `specification` also compares them with each other, the finished ones included. Two contradict each other when they give the same thing different interfaces, deliver it twice, or stand in an order that cannot work, or when one relies on what the other rules out or removes. That is a defect of the roadmap, unless both are finished.

## The project's rules

No reviewer has the rules of a project built in. They come from the project's [guidance documents](../review/guidance-documents.md), which can be for some reviewers alone. `follow-up` cannot be named in one, and reads all that apply to the change, whoever they are for. So do the refuters.

A reviewer of a change looks for broken rules [in the whole of each file the change touches](old-violations.md#what-is-looked-for), except in a follow-up. Everything else it looks for in the change alone.

## Choosing them

`reviewers`, an argument of [both](code-review-engine.md#arguments) [scripts](plan-review-engine.md#arguments), names the ones to run.

- **Left out,** a change gets the first seven of its table, and a document those that run on it by default.
- **A list is taken as it is.** It can name any reviewer of the same mode, so `scope` can be run on a plan. For a roadmap the list holds for its phases too.
- **An unknown name is passed over** without an error. The result lists the ones that were selected, in [`selected`](code-review-engine.md#coverage-and-merging).
- **Too few are not refused.** A change without `ac` is reviewed, and its outcome is `escalated`. On Codex [it can be `reviewed`](codex-runtime.md#who-does-what).

In a follow-up the argument has no effect.

## Security

`security` runs only in a project that states a [trust model](../review/guidance-documents.md#trust-model). The script learns that from [`rules`](code-review-engine.md#rules-and-earlier-reviews). Without one the reviewer is taken out of the selection, also when `reviewers` names it, and the review is complete without it. If no other was named, no agent starts.

The result then says in [`trustModel`](code-review-engine.md#coverage-and-merging) that security was not reviewed. When the caller does not say whether there is a trust model, `security` runs as chosen, and the result says that too. [Why](../../decisions/no-security-review-without-a-trust-model.md) is a decision of its own.

## Refusals

| Message | Cause |
|---|---|
| `review: the caller-supplied reviewer set resolved to NO reviewer …` | No name in `reviewers` is one of the mode, or the list is empty. For the change of a phase or task the outcome is `escalated`, with this text in the reason. For [other commits](code-review-engine.md#without-an-item), for a document and [on Codex](codex-runtime.md#failures) the review ends with this error |
