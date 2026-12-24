---
title: Comments and lint exceptions
kind: practice
stages: [plan, implement, review]
scope: ["rdm-*/**/*.rs"]
---

The doc comments of a public API are covered by [`PRINCIPLE-8`](api-docs.md#principle-8--public-api-is-fully-documented).

### RUST-4 — A lint exception is small and gives its reason

An `allow` or `expect` attribute sits on the smallest item it can, and gives its reason in the attribute: `#[allow(clippy::too_many_arguments, reason = "…")]`.

Much existing code breaks this rule. It binds new and changed code.

#### Why

An exception on a module also silences the lint for code written later. Without a reason, nobody can tell whether the exception is still needed.

### RUST-5 — Comments say why, not when

A comment says why the code is as it is: a constraint, a case that is easy to miss, a simpler form that does not work. It holds no roadmap, phase or review history, which belongs in git and the plan repo.

Much existing code breaks this rule. It binds new and changed code.

#### Why

The next reader needs the constraint, not the story of how it was found. A phase number means nothing to someone without the plan repo, and it stays in the file long after the phase is done.

### RUST-6 — Code cites the spec section it implements

A comment cites the section as `docs/specs/….md#heading`, at the place where the code decides that behavior, and not on every function on the way there. [Citing documents from code](../citations.md#writing-a-citation) says how a citation is written.

#### Why

A citation leads from the code to the behavior it must keep, and `rdm citation` leads back. One at each decision answers "where is this decided?"; one on every function answers nothing.
