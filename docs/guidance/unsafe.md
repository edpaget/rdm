---
title: Unsafe code
kind: architecture
stages: [implement, review]
scope: ["rdm-*/**/*.rs"]
reviewers: [correctness, security]
---

### PRINCIPLE-10 — No Unsafe Without Safety Comments

`unsafe` blocks and functions require a `// SAFETY:` comment explaining the invariant that makes the usage sound. Prefer safe alternatives.

- **Justify, don't just annotate.** The safety comment must explain *why* the invariant holds, not just restate the requirement. "SAFETY: the pointer is non-null" is insufficient; "SAFETY: `alloc()` returns a non-null pointer or panics, so this pointer is guaranteed non-null" is acceptable.
- **Prefer safe alternatives.** If a safe API exists that accomplishes the same goal with acceptable performance, use it. `unsafe` is a last resort, not an optimization shortcut.

#### Why

`unsafe` is Rust's escape hatch from the borrow checker and type system. Every `unsafe` block is a promise that the programmer has verified an invariant the compiler cannot check. Without a comment explaining that verification, the promise is unauditable.
