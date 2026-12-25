# rdm's documentation

Each directory holds one kind of document. [`DOC-1`](standards/documentation.md#doc-1--each-document-is-one-of-four-kinds) says what belongs in each.

| Directory | Holds |
|---|---|
| [`docs/standards/`](standards/README.md) | How rdm is built: rules, practices and premises |
| [`docs/specs/`](specs/README.md) | What rdm does now, one page per capability |
| [`docs/decisions/`](decisions/README.md) | Why each binding choice was made |
| [`docs/guides/`](guides/README.md) | How to do a task |

The documents outside these directories are listed here.

| Document | What it is for |
|---|---|
| [Architecture](architecture.md) | The crates, and how they fit together |
| [Autonomous roadmap loop](autonomous-loop.md) | How `rdm-autopilot` drives a roadmap to `reviewed`, and when it stops |
| [Codex runtime](codex-runtime.md) | The Node runner for reviews and estimates on Codex |
| [Escalation protocol](escalation-protocol.md) | When an autonomous run asks a person, and what it records |
| [Estimator history eval](estimator-history-eval.md) | Whether difficulty ratings predict outcomes |
| [Extension architecture](extension-architecture.md) | The design of the kernel and its extensions, and what the shared crates hold |
| [The extension host](extension-host.md) | The contract an extension is written against |
| [The executable extension protocol](extension-protocol.md) | The messages between rdm and an extension that is its own program |
| [Model and effort profiles](model-profiles.md) | How `rdm model resolve` picks a model and an effort |
| [Plugin distribution](plugin-distribution.md) | How the Claude Code plugin is laid out, named and generated |
| [REST API](rest-api.md) | Endpoints, content negotiation and errors |
| [Run accounting](run-accounting.md) | What `rdm cost` counts, and how |
| [Workflow schemas](workflow-schemas.md) | Conventions of the workflow scripts, and the data they exchange |
| [Workflow or prose](workflow-vs-prose-boundary.md) | What makes a unit a workflow or a skill |
