---
title: Rust code
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-*/**/*.rs", "rdm-*/Cargo.toml"]
reviewers: [correctness, architecture, architectural-fit]
---

What Rust code may do. How it is commented and how it excepts itself from a lint is in [Comments and lint exceptions](code-comments.md).

### RUST-1 — Library code does not panic on bad input

Library code returns an error when its input is bad. `expect` is only for what cannot happen, and its message says why it cannot. There is no bare `unwrap()` outside tests.

Some existing code breaks this rule, with a bare `unwrap()` or an `expect` message that gives no reason. It binds new and changed code.

#### Why

A panic in a library takes down a server request or a whole CLI run, and the user gets a panic message where an error would have told them what to correct. When an `expect` does fire, its message is the only record of the assumption that was wrong.

### RUST-2 — Only binaries print

Library crates return data or text, and the binary that called them prints it.

`rdm-server` is a library and writes operator warnings to stderr, so existing code breaks this rule. It binds new and changed code.

#### Why

Only the binary knows the output format it was asked for and where its output goes. A line printed from a library corrupts JSON output, and a test or another caller cannot catch it.

### RUST-3 — Git is run through `rdm-git`

No other crate starts a `git` process. `rdm-devtools` is exempt.

#### Why

`rdm-git` runs git so that it never stops to ask for a password or open an editor. A git process started elsewhere can hang a server, an agent or a CI job that has nobody to answer it. `rdm-devtools` is run by hand in this repository and is not shipped.

### RUST-7 — Every optional feature builds when it is switched off

A crate compiles with any one of its optional features switched off, and with all of them off. Code that needs a feature is compiled only with it.

#### Why

A user who builds rdm without the server or without git gets a smaller binary with fewer dependencies. Nothing in the default build shows that the smaller one is broken.
