---
title: Public API documentation
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-{core,devtools,extkit,git,host,html,kernel,process,server,transcript}/**", "rdm-ext-*/**", "rdm-store-*/**"]
reviewers: [api-docs, architectural-fit]
---

### PRINCIPLE-8 — Public API Is Fully Documented

`rdm-core` and `rdm-kernel` enforce `#![warn(missing_docs)]`. Every public type, function, method, and module has a doc comment.

- **`# Errors` is required on `Result`-returning functions.** List each error variant and when it occurs. This is the function's contract with its callers.
- **`# Panics` is required if the function can panic.** Describe the conditions. Callers need to know what invariants they must uphold.
- **`# Examples` are encouraged on public entry points.** Doctests serve as both documentation and regression tests.
- **`# Safety` is required on any `unsafe fn`.** Document the invariants the caller must uphold.
- **Prefer self-documenting signatures.** Descriptive parameter names and newtypes are better than `# Arguments` sections. If the type signature tells the story, don't repeat it in prose.

#### Why

`rdm-core` is a library. Its public API is a contract. Undocumented functions force consumers to read the implementation to understand behavior, error conditions, and edge cases. `warn(missing_docs)` makes documentation a compile-time requirement, not an afterthought.
