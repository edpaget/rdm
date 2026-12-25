---
title: Error handling
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-*/**"]
reviewers: [correctness, architecture, architectural-fit]
---

### PRINCIPLE-5 — Matchable Error Enums in Core

`rdm-core` uses hand-written error enums that implement `std::error::Error` and `Display`. Errors are matchable — no `anyhow`, no `Box<dyn Error>`, no type erasure in the library.

- **Each error variant is a domain concept.** `Error::ProjectNotFound`, `Error::DuplicateSlug`, `Error::FrontmatterParse` — each variant represents a specific failure mode that callers can match on and handle differently.
- **Display messages are user-facing.** The `Display` impl for each variant produces an actionable message: what went wrong and what the user can do about it. No raw debug output, no backtraces, no implementation details.
- **Consumers add context, not core.** CLI and server crates may wrap core errors with `anyhow::Context` to add interaction-layer details (e.g., "while processing the `roadmap show` command"). Core itself does not use `anyhow`.
- **User-facing errors are actionable.** CLI and server error output must state what went wrong and what the user can do about it. Never surface raw debug output or backtraces by default.
- **HTTP status mapping is mechanical.** The server crate maps each error variant to an HTTP status code, and to the title and detail of an answer in the format that [`PRINCIPLE-11`](http.md#principle-11--content-negotiation-at-the-http-boundary) asks for. [Statuses](../specs/server/errors.md#statuses) lists them. This mapping is exhaustive — adding a new variant to the core enum forces the server to handle it. It covers `rdm_core::Error` only: an extension's own errors reach the server, if ever, through the extension host's error classes.
- **An extension crate keeps its own matchable error enum.** A feature moved out of core (`rdm-ext-runs`) declares its refusals as its own enum, wrapping every `rdm_core::Error` it passes on as one transparent variant (`Core`) whose `Display` and `source()` are the core error's, so an error chain prints exactly as it did in core. It maps to an `ExtensionError` through `rdm-extkit`, keeping the code and class each refusal had as a core variant.
- **Kernel errors are their own closed enum.** `rdm_kernel::Error` holds exactly what the kernel raises and what a backend raises through its traits. `rdm_core::Error` converts each kernel variant into a like-named core variant with the same message (`From<rdm_kernel::Error>`, one exhaustive match), so `?` carries a kernel error into core and the server's mapping over `rdm_core::Error` stays exhaustive: a new kernel variant does not compile until the conversion handles it. A view check's refusal crosses the kernel as an opaque `ViewError` (`Error::ViewRefused`), the one type-erased payload, because the kernel cannot name the domain error a check raises; the conversion downcasts it back into the original `rdm_core::Error`.

#### Why

Matchable errors let each consumer handle failures appropriately. The CLI can print a helpful message; the server can return the right status code; a library consumer can programmatically recover. Type-erased errors force every consumer into string matching or catch-all handling.
