---
title: Interaction layers
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-cli/**", "rdm-server/**", "rdm-ext-web/**", "rdm-html/**"]
---

### PRINCIPLE-2 — Interaction Layers Are Thin Adapters

CLI commands, HTTP handlers, and any future interaction modes parse input, dispatch host operations, and format output. They contain no business logic of their own. [Requests](../specs/architecture/requests.md) says how a command and a request become an operation.

- **CLI commands are argument parsing + operation calls.** A command is generated from a host operation: its arguments become the operation's input, and the output is printed. If a CLI handler needs an `if` that isn't about argument validation or output formatting, that logic probably belongs in an extension.
- **HTTP handlers are extractors + operation calls.** A route's handler takes path params, query params, and request body; calls host operations through the request's session; and renders their outputs. The server's own are `axum` handlers over any operation and any kind; the project pages' are the operations of the `web` extension, which the server calls as it calls any extension's route. Content negotiation and error-to-status-code mapping (by the error's class) are the handler's only responsibilities.
- **No cross-contamination.** CLI code must never import from the server crate or vice versa. Shared concerns go in an extension's operations, or in core when more than one extension must agree on them.

#### Why

Thin adapters are easy to test, easy to replace, and impossible to accidentally couple to a specific interaction mode. If business logic lives in a CLI handler, the HTTP API can't use it without duplication.
