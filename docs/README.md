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
| [Estimator history eval](estimator-history-eval.md) | Whether difficulty ratings predict outcomes |
| [Extension architecture](extension-architecture.md) | The design of the kernel and its extensions, and what the shared crates hold |
| [The extension host](extension-host.md) | The contract an extension is written against |
| [The executable extension protocol](extension-protocol.md) | The messages between rdm and an extension that is its own program |
| [REST API](rest-api.md) | Endpoints, content negotiation and errors |
