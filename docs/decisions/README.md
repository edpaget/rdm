# Decisions

Why each binding choice was made. A record here explains a choice and does not describe what rdm does now: it links the document that does.

Each record gives the date, the decision, the reasons, what was rejected and what would reopen it. **Original** is a command that prints the longer document the record was made from, as it was before it was removed. A record is replaced, not extended, when its decision changes.

## Plan data

| Record | Decision |
|---|---|
| [Git for remotes, merges and worktrees](git-command-for-remotes-and-merges.md) | `gix` does local object work. Clone, fetch, push, merge and worktrees run the installed `git` |
| [No generated index](no-generated-index.md) | rdm generates no `INDEX.md` and has no command that does |
| [Commit one session's changes](commit-one-sessions-changes.md) | `rdm commit`, `rdm status` and `rdm discard` cover only what the caller's own session wrote |
| [Prefer splitting a session](prefer-splitting-a-session.md) | When session identity is uncertain, one session's work is split and two sessions are never merged |
| [The server stages by default](server-stages-by-default.md) | `rdm serve` stages writes, says so on every one, and commits only with `--autocommit` |
| [Refuse stale writes by content](refuse-stale-writes-by-content.md) | A write or commit over content another session changed is refused, by comparing the content |
| [Session state in the git directory](session-state-in-the-git-directory.md) | What rdm records about sessions is kept where a commit of the whole tree cannot take it in |
| [Changeset journals are appended to](changeset-journals-are-appended-to.md) | A commit adds to a session's journal. Only a clean-up rewrites it, under a lock |
| [Phase files are never renamed](phase-files-are-never-renamed.md) | A phase is named by its file and ordered by a number in it. Old files keep their names |
| [Commit links are source links](commit-links-are-source-links.md) | A commit is linked as `rdm:src@<sha>`, and has no link name of its own |
| [Annotations of any revision](annotations-of-any-revision.md) | A path without a revision finds annotations of every revision, and lines are never translated |
| [A tour ends its lists of names](a-tour-ends-its-lists-of-names.md) | The names in a tour are limited too. A list that ends says how many it leaves out, with the first and the last |

## Extensions

| Record | Decision |
|---|---|
| [The kernel knows no feature](the-kernel-knows-no-feature.md) | The kernel knows documents, links and changesets, and no task, status or review |
| [One extension API](one-extension-api.md) | Built-in extensions and programs use one API, and the built-in ones get no shortcut |
| [Extensions do not depend on each other](extensions-do-not-depend-on-each-other.md) | One extension reaches another through the host. What two have to agree on lies below both |
| [Links are read in bulk](edges-are-read-in-bulk.md) | The kernel gives all links of a project at once. Following them is left to extensions |
| [Writes are checked twice](writes-are-checked-twice.md) | A write is checked for each document, and again as a whole changeset |
| [A check changes nothing](a-check-changes-nothing.md) | An extension that checks a write can refuse it, and not change it |
| [Unknown values keep their text](unknown-values-keep-their-text.md) | A value without a schema is kept as it was written |
| [References are full links](references-are-full-links.md) | Fields that name a document hold `rdm:` links. Short names are still read |
| [Tags belong to the kernel](tags-belong-to-the-kernel.md) | Tags are the one thing with a meaning that the kernel knows |
| [An override travels in the context](an-override-travels-in-the-context.md) | The reason to pass the gate is part of the call's context, and not an input of each operation |
| [A missing extension refuses everything](a-missing-extension-refuses-everything.md) | A plan repo whose required extension is missing is not even read |
| [The kernel reads source repositories](the-kernel-reads-source-repositories.md) | The kernel reads source repositories, and never writes them |
| [Trust is by path](trust-is-by-path.md) | A program is trusted by its path, and not by its content |
| [Extensions may render their output](extensions-may-render-their-output.md) | rdm prints a result from its schema, unless the extension says how |
| [Extension, not plugin](extension-not-plugin.md) | It is called an extension, because "plugin" and "hook" mean something else already |
| [Undeclared keys move to the end](undeclared-keys-move-to-the-end.md) | Keys that rdm does not know follow those that it does |
| [Extension HTML is not cleaned](extension-html-is-not-cleaned.md) | HTML of a trusted extension goes into the page as it is |
| [The API has its own version](the-api-has-its-own-version.md) | The extension API is versioned apart from rdm |
| [Problems are warnings on the result](problems-are-warnings-on-the-result.md) | An operation reports a problem that it worked around beside its result |
| [One call at a time](one-call-at-a-time-per-program.md) | Requests to a server take turns with the process of an extension |

## The server

| Record | Decision |
|---|---|
| [HTTP serves a stated list](http-serves-a-stated-list.md) | Which operations on commits, sessions and remotes are served is a list, and not a mark on each |
| [Every operation has an address](every-operation-has-an-address.md) | Operations and kinds of document have general addresses, beside those of the resources |
| [Syncing is opt-in](syncing-is-opt-in.md) | Requests reach a remote only on a server whose owner allows it |
| [Access settings are the owner's](access-settings-are-the-owners.md) | The plan repo's `rdm.toml` cannot set who may use the server |
| [Cloudflare tokens are not verified](cloudflare-tokens-are-not-verified.md) | rdm reads the user from the token, and leaves checking it to `cloudflared` |
| [An unclear user has no access](an-unclear-user-has-no-access.md) | A request is refused when its user cannot be read |
| [Hidden commits are answered as missing](hidden-commits-are-answered-as-missing.md) | For a client of the server, a commit that no branch or tag leads to does not exist |

## Review and the autonomous lane

| Record | Decision |
|---|---|
| [Workflows hold only judging agents](workflows-hold-only-judging-agents.md) | A workflow script dispatches only agents that judge. The caller reads and writes, and passes names, never documents |
| [Codex judgments run through `codex exec`](codex-judgments-run-through-codex-exec.md) | Each Codex judgment is a fresh `codex exec`, and its parent process does all writes |
| [`reviewed` is gated by rdm](reviewed-is-gated-by-rdm.md) | rdm itself refuses `reviewed` without an approved plan and a matching change review |
| [No status `planned`](no-planned-status.md) | rdm has no status `planned`. Whether an item has an approved plan is read from the plan |
| [Unreviewed documents are not marked](unreviewed-documents-are-not-marked.md) | Nothing on an item says that its document awaits a review. Whether it had one is read from its reviews |
| [Reviews store bare commits](reviews-store-bare-commits.md) | A review stores commit ids. Links are made from them when it is read |
| [Change reviews read the configured source](change-reviews-read-the-configured-source.md) | A change review falls back to the configured repository. `link check` reads only the checkout it runs in |
| [Follow-ups approve through their chain](follow-ups-approve-through-their-chain.md) | An approving follow-up counts only with the reviews it builds on, back to a full one |
| [The gate is off by default](the-reviewed-gate-is-off-by-default.md) | `reviewed` is not checked until a plan repo or a project turns the gate on |
| [The override is for people](the-override-is-for-people.md) | No orchestrating skill passes over the gate. A person can, with a reason |
| [The override never covers a dirty worktree](the-override-never-covers-a-dirty-worktree.md) | The override passes over missing records, never over uncommitted work |
| [One verify command](one-verify-command.md) | A project has one verify command, which rdm runs whole |
| [Guessed verify commands are not configured](guessed-verify-commands-are-not-configured.md) | A command that an agent worked out goes into the item's plan, never into the configuration |
| [Work lands by fast-forward](land-by-fast-forward.md) | Work lands by rebase and fast-forward. Where that is not possible the landing stops |
| [Landing is asked for](landing-is-asked-for.md) | Reviewed work stays on its branch until someone asks for it to be landed |
| [Landed phases share the landed commit](landed-phases-share-the-landed-commit.md) | Every phase that lands with a roadmap's branch records the landed tip |
| [A branch lands whole or not at all](whole-branches-land.md) | A branch lands only when approving reviews cover each of its commits. No part of it lands alone |
| [One review after a rebase](one-review-after-a-rebase.md) | Commits are not followed through a rebase. The new range is reviewed once, for all phases together |
| [Reviewed commits are kept](reviewed-commits-are-kept.md) | A ref keeps the commits of each submitted change review, and the items record what landed |
| [Plan reviewers stay separate](plan-reviewers-stay-separate.md) | Each subject of a review has its own finder. The ones that always run are not merged |
| [Refuter calls are shared](refuter-calls-are-shared.md) | One refuter checks several findings and gives each its own verdict |
| [Refuters stay on the strongest model](refuters-stay-on-the-strongest-model.md) | Refuters are not moved to a cheaper model |
| [Refuter precision by replay](refuter-precision-by-replay.md) | Refuter quality is measured by replaying recorded findings, whose data is never committed and whose reports change no default |
| [Token cost basis](token-cost-basis.md) | Token cost is counted from transcripts, once for each request, in four classes |
| [Drivers are skills](drivers-are-skills.md) | What drives a roadmap or one item is a skill, not a workflow script |
| [The driver runs in the main session](the-driver-runs-in-the-main-session.md) | The driver of an item is started with `Skill`. An agent could not start the reviews |
| [A run drives one roadmap](a-run-drives-one-roadmap.md) | An unattended run works on the roadmap it was given and on no other |
| [A parked phase ends the run](a-parked-phase-ends-the-run.md) | A run stops at the first phase that needs a person |
| [A parked phase stops every run](a-parked-phase-stops-every-run.md) | rdm offers no phase behind a parked one, so the next run stops there too, on every host |
| [Park instead of asking](park-instead-of-asking.md) | An unattended run records what it cannot decide and stops. It does not wait for an answer |
| [Rework is bounded by progress](rework-is-bounded-by-progress.md) | Fixing goes on while each round brings something new, and not for a set number of rounds |
| [Late rounds hold back less](late-rounds-hold-back-less.md) | After two rounds of fixes only serious findings hold the work back |
| [No security review without a trust model](no-security-review-without-a-trust-model.md) | Security is reviewed only in a project that says whom it trusts, and a review without it says so |
| [Triage reads the item's own reviews](triage-reads-the-items-own-reviews.md) | A dispatch works through the reviews of its own item, not those of the project |
| [The engine decides on a re-review](the-engine-decides-on-a-re-review.md) | A rule in the review script says what is reviewed again. The driver does not judge it |
| [Comments of an approval are worked on](comments-of-an-approval-are-worked.md) | The implementer gets the comments that an approving plan review left open |
| [Shared logic is copied into scripts](shared-logic-is-copied-into-scripts.md) | Workflow scripts hold copies of shared logic, made by a generator, because they can load no other file |
| [The binary and the project are arguments](binary-and-project-are-arguments.md) | A workflow script gets both when it is started, not when it is written out |
| [The binary defaults to `PATH`](the-binary-defaults-to-path.md) | A script without a binary runs `rdm`, and does not look whether it exists |
| [Reproductions use a throwaway worktree](reproductions-use-a-throwaway-worktree.md) | A refuter runs code in a worktree that rdm makes, not in one that the host isolates |
| [Reproductions are asked for](reproductions-are-asked-for.md) | A review runs the change's code only when the caller says whose it is |
| [Effort comes from agent definitions](effort-comes-from-agent-definitions.md) | A planner or implementer gets its effort from a definition that rdm ships |
| [Scripts keep their prefix](engine-names-keep-their-prefix.md) | A workflow script is called `rdm-wf-…`, in the plugin too |
| [Plugin skills drop the prefix](plugin-skills-drop-the-prefix.md) | The plugin's skills are `rdm:roadmap`, not `rdm:rdm-roadmap` |

## Models and cost

| Record | Decision |
|---|---|
| [Tiers stand for a model and an effort](tiers-map-to-model-and-effort.md) | A tier stands for a model together with an effort, on each host |
| [Nothing defaults to `frontier`](nothing-defaults-to-frontier.md) | No step starts at the highest tier unless someone asks for it |
| [Escalation needs an outside signal](escalation-needs-an-outside-signal.md) | A step escalates on a count of failed rounds, not on an agent's own opinion |
| [Effort rises before the tier](effort-rises-before-the-tier.md) | Escalation raises the effort first, and then the tier |
| [The refuter matches the implementer](the-refuter-matches-the-implementer.md) | The refuter's tier is at least that of the implementer |
| [A second provider is opt-in](a-second-provider-is-opt-in.md) | Reviewers of a second provider run only when a model is named for them |
| [Presets change no tier](presets-change-no-tier.md) | A preset changes what a tier stands for, not the tier of a step |
| [Runs join spend by time](runs-join-spend-by-time.md) | Spend is joined to a phase by when it was worked on |
| [A run gets its sessions from the environment](a-run-gets-its-sessions-from-the-environment.md) | A host names the sessions of a run in a variable, and the `rdm run` commands write them |
| [Unplaced spend is shown](unplaced-spend-is-shown.md) | Spend that belongs nowhere is listed. It is not spread, and not left out |
| [The formula's scorer](the-formulas-scorer.md) | The formula that is judged for rating difficulty has the scores of `kev-9b-16k`. One with a hosted model's scores is its reference |

## Agent sessions

| Record | Decision |
|---|---|
| [Codex has no background place](codex-has-no-background-place.md) | rdm starts Codex in tmux or in an editor, and not in the background |
| [An option without an equivalent is refused](an-option-without-an-equivalent-is-refused.md) | rdm refuses what an agent has nothing for, and never picks another place |
| [Codex sessions stay in their window](codex-sessions-stay-in-their-window.md) | rdm keeps a Codex session off Codex's shared server, so that `stop` ends it |
| [Editor commands belong to the user](editor-commands-belong-to-the-user.md) | A plan repo cannot set the commands that open and show a session in an editor |
| [Agent sessions are not plan data](agent-sessions-are-not-plan-data.md) | Sessions are recorded in the user's state directory, and are no kind of document |

## Hosts and installing

| Record | Decision |
|---|---|
| [The plugin tree is checked in](the-plugin-tree-is-checked-in.md) | The plugin is committed as files, and a test compares it with the generator, but for the version |
| [This repository does not install its plugin](this-repository-does-not-install-its-plugin.md) | rdm is developed with its local lane |
| [The plugin ships static agents](the-plugin-ships-static-agents.md) | Definitions for models of one's own come from `rdm agent-config`, not from the plugin |
| [Codex runs have their own session](codex-runs-have-their-own-session.md) | Each Codex run stages and commits in a session of its own |
| [Uncertain writes are not repeated](uncertain-writes-are-not-repeated.md) | A Codex run reports a write whose result is unknown, and does not make it again |
| [Claude's session comes before pi's](claudes-session-comes-before-pis.md) | When the session variables of both are set, those of Claude Code decide |
| [pi runs Claude's scripts](pi-runs-claudes-scripts.md) | pi runs the same workflow scripts as Claude Code |
| [A wrong setting fails the call](a-wrong-setting-fails-the-call.md) | In pi, a wrong model, effort, option or time limit fails the whole call |
| [A tool failure parks nothing](a-tool-failure-parks-nothing.md) | In pi, a failure of the tools fails the whole call, and the item keeps its status |
| [In doubt a repeated call runs again](in-doubt-a-repeated-call-runs-again.md) | In pi, a call made again gets an earlier result only if there is a sign that this one did not arrive |
| [Roles have no time limit](roles-have-no-time-limit.md) | In pi, the agents of a workflow have a time limit, and planners and implementers none |
| [A role gets no added trust](a-role-gets-no-added-trust.md) | rdm gives an agent in pi no trust that the user did not give |

## Testing and tooling

| Record | Decision |
|---|---|
| [Workflow JavaScript is tested under Node](workflow-javascript-is-tested-under-node.md) | Rust tests run the shipped JavaScript in a Node process, and Rust owns the scenarios and assertions |
| [Slow checks stay out of the commit hook](slow-checks-stay-out-of-the-commit-hook.md) | This repository's commit hook runs only quick checks. The slow ones run once for each phase, and at landing |

## Documents

| Record | Decision |
|---|---|
| [No formal spec system](no-formal-spec-system.md) | rdm has no spec entity, requirement numbers or landing gate. Specs are plain markdown that code cites |
| [Guidance is selected per agent](guidance-is-selected-per-agent.md) | Guidance is several documents, selected by stage, path and reviewer, and read at the base of a change |
| [Standing deviations become proposed tasks](standing-deviations-become-proposed-tasks.md) | Old breaches of a standard are proposed as tasks. They never gate, and are never fixed automatically |

## Deleted without a record

Two older documents held no choice that still binds. These commands print them:

| Document | What it was |
|---|---|
| `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/gix-reftable-status.md` | A status note on git's reftable format in `gix`, which advised doing nothing |
| `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/review-evidence-closeout.md` | A reconciliation of the review records of one finished piece of work |
