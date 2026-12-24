# rdm's documentation

Each directory holds one kind of document. [`DOC-1`](standards/documentation.md#doc-1--each-document-is-one-of-four-kinds) says what belongs in each.

| Directory | Holds |
|---|---|
| [`docs/standards/`](standards/README.md) | How rdm is built: rules, practices and premises |
| `docs/specs/` | What rdm does now, one page per capability |
| [`docs/decisions/`](decisions/README.md) | Why each binding choice was made |
| `docs/guides/` | How to do a task |

`docs/specs/` and `docs/guides/` do not exist yet. The documents outside these directories are listed here.

| Document | What it is for |
|---|---|
| [Architecture](architecture.md) | The crates, and how they fit together |
| [Autonomous roadmap loop](autonomous-loop.md) | How `rdm-autopilot` drives a roadmap to `reviewed`, and when it stops |
| [Bootstrap and init](bootstrap-init.md) | Setting up a plan repo and its configuration |
| [Change reviews](change-reviews.md) | Reviews of code: `change/<sha>` targets, anchors, recorded guidance |
| [Citing documents from code](citations.md) | How a comment cites a document section, and `rdm citation` |
| [Claude Code web sandbox](claude-code-web.md) | Using a plan repo from a Claude Code web session |
| [Codex execution spike](codex-orchestration-spike.md) | The experiment that showed Codex can run the review logic |
| [Codex runtime](codex-runtime.md) | The Node runner for reviews and estimates on Codex |
| [Codex support](codex-support.md) | Setting up the Codex skills, and what they can do |
| [Codex regression tests](codex-test-migration.md) | Which Rust tests own the Codex scenarios |
| [Core-enforced gates](core-enforced-gates.md) | The `reviewed` gate: what it checks, and how to override it |
| [Dev harnesses](dev-harnesses.md) | Test suites with special needs, and accepting a change in CLI output |
| [Emacs package](emacs.md) | Installing and using the Emacs package |
| [Escalation protocol](escalation-protocol.md) | When an autonomous run asks a person, and what it records |
| [Estimator history eval](estimator-history-eval.md) | Whether difficulty ratings predict outcomes |
| [Tags](expand-tag-support.md) | Tagging roadmaps, phases and tasks, and filtering by tag |
| [Extension architecture](extension-architecture.md) | The design of the kernel and its extensions, and what the shared crates hold |
| [The extension host](extension-host.md) | The contract an extension is written against |
| [The executable extension protocol](extension-protocol.md) | The messages between rdm and an extension that is its own program |
| [File formats](file-formats.md) | Every file of a plan repo, and its fields |
| [Collapsing the plan finders](finder-collapse.md) | A measurement of one plan finder against three |
| [Consolidating git on `gix`](gix-migration-spike.md) | Why some git operations still run the `git` command |
| [Reftable support in `gix`](gix-reftable-status.md) | What the reftable ref format needs from `gix` |
| [Guidance documents](guidance.md) | Writing, scoping and selecting guidance with `rdm guidance` |
| [Index removal](index-removal.md) | Why rdm generates no `INDEX.md` |
| [Landing reviewed work](landing.md) | How `rdm-land` merges a reviewed item and removes its worktree |
| [`rdm:` link grammar](link-grammar.md) | The links a plan document can carry |
| [Lost-update evaluation](lost-update-evaluation.md) | How two sessions are kept from overwriting each other |
| [The mechanical-agent sweep](mechanical-agent-inventory.md) | Why workflows contain only agents that judge |
| [Model and effort profiles](model-profiles.md) | How `rdm model resolve` picks a model and an effort |
| [Phase identity](phase-identity.md) | How a phase is named, and why reordering renames nothing |
| [Plan review and the `planned` status](plan-review-gate-policy.md) | Why there is no plan-review tag gate and no `planned` status |
| [Plugin distribution](plugin-distribution.md) | How the Claude Code plugin is laid out, named and generated |
| [Refuter batching](refuter-batching.md) | A measurement of how many findings one refuter takes |
| [Refuter model tiering](refuter-model-tiering.md) | A measurement of cheaper models for refuters |
| [REST API](rest-api.md) | Endpoints, content negotiation and errors |
| [Review-evidence closeout](review-evidence-closeout.md) | A reconciliation of the review records of one past roadmap |
| [Run accounting](run-accounting.md) | What `rdm cost` counts, and how |
| [Running the server](running-the-server.md) | Running `rdm serve` for yourself or for others |
| [SlopCodeBench](scbench-benchmark.md) | Running the maintainability benchmark |
| [Scoping model decision](scoping-model-decision.md) | Why a commit covers one session's changes |
| [Session identity](session-identity.md) | How rdm tells sessions apart, and the changeset journal |
| [Specs and standards](specs-and-standards.md) | The proposal for documents that outlive roadmaps |
| [Subagent dispatch enforcement](subagent-dispatch-enforcement.md) | Making the dispatch skills use subagents |
| [Test migration inventory](test-migration-inventory.md) | Where each former shell harness is now tested |
| [Token baseline](token-baseline.md) | A measurement of what the autonomous lane spends |
| [Tours of a change](tours.md) | `rdm tour`: a change in the order of the sections that explain it |
| [The verify gate](verify-gate.md) | `dispatch.verify`: the command that must pass before review |
| [Workflow schemas](workflow-schemas.md) | Conventions of the workflow scripts, and the data they exchange |
| [Workflow or prose](workflow-vs-prose-boundary.md) | What makes a unit a workflow or a skill |
| [Refuter effort](bench/refuter-effort.md) | A measurement of two effort settings for the refuter |
| [Refuter precision](bench/refuter-precision.md) | How historical findings are labelled by a judge |
| [Refuter precision corpus](bench/refuter-precision-corpus.md) | How the corpus of historical findings is mined |
| [Refuter replay](bench/refuter-replay.md) | How two refuter profiles are compared on that corpus |
