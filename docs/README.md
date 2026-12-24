# rdm's documentation

Each directory holds one kind of document. [`DOC-1`](standards/documentation.md#doc-1--each-document-is-one-of-four-kinds) says what belongs in each.

| Directory | Holds |
|---|---|
| [`docs/standards/`](standards/README.md) | How rdm is built: rules, practices and premises |
| `docs/specs/` | What rdm does now, one page per capability |
| [`docs/decisions/`](decisions/README.md) | Why each binding choice was made |
| [`docs/guides/`](guides/README.md) | How to do a task |

`docs/specs/` does not exist yet. The documents outside these directories are listed here.

| Document | What it is for |
|---|---|
| [Architecture](architecture.md) | The crates, and how they fit together |
| [Autonomous roadmap loop](autonomous-loop.md) | How `rdm-autopilot` drives a roadmap to `reviewed`, and when it stops |
| [Change reviews](change-reviews.md) | Reviews of code: `change/<sha>` targets, anchors, recorded guidance |
| [Citing documents from code](citations.md) | How a comment cites a document section, and `rdm citation` |
| [Codex runtime](codex-runtime.md) | The Node runner for reviews and estimates on Codex |
| [Core-enforced gates](core-enforced-gates.md) | The `reviewed` gate: what it checks, and how to override it |
| [Escalation protocol](escalation-protocol.md) | When an autonomous run asks a person, and what it records |
| [Estimator history eval](estimator-history-eval.md) | Whether difficulty ratings predict outcomes |
| [Tags](expand-tag-support.md) | Tagging roadmaps, phases and tasks, and filtering by tag |
| [Extension architecture](extension-architecture.md) | The design of the kernel and its extensions, and what the shared crates hold |
| [The extension host](extension-host.md) | The contract an extension is written against |
| [The executable extension protocol](extension-protocol.md) | The messages between rdm and an extension that is its own program |
| [File formats](file-formats.md) | Every file of a plan repo, and its fields |
| [Guidance documents](guidance.md) | Writing, scoping and selecting guidance with `rdm guidance` |
| [Landing reviewed work](landing.md) | How `rdm-land` merges a reviewed item and removes its worktree |
| [`rdm:` link grammar](link-grammar.md) | The links a plan document can carry |
| [Model and effort profiles](model-profiles.md) | How `rdm model resolve` picks a model and an effort |
| [Phase identity](phase-identity.md) | How a phase is named, and why reordering renames nothing |
| [Plan review and the `planned` status](plan-review-gate-policy.md) | Why there is no plan-review tag gate and no `planned` status |
| [Plugin distribution](plugin-distribution.md) | How the Claude Code plugin is laid out, named and generated |
| [REST API](rest-api.md) | Endpoints, content negotiation and errors |
| [Run accounting](run-accounting.md) | What `rdm cost` counts, and how |
| [Session identity](session-identity.md) | How rdm tells sessions apart, and the changeset journal |
| [Tours of a change](tours.md) | `rdm tour`: a change in the order of the sections that explain it |
| [The verify gate](verify-gate.md) | `dispatch.verify`: the command that must pass before review |
| [Workflow schemas](workflow-schemas.md) | Conventions of the workflow scripts, and the data they exchange |
| [Workflow or prose](workflow-vs-prose-boundary.md) | What makes a unit a workflow or a skill |
