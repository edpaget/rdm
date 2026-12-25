# Extensions do not depend on each other

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

An extension never links the crate of another one. It calls the other's operations through the host. What two of them have to agree on, such as the spelling of a link, lies below both, in [the shared layer](../specs/architecture/shared-layer.md#what-is-shared). [Layering](../standards/layering.md#what-each-crate-may-depend-on) has the rule for code.

## Why

- **[There is one API](one-extension-api.md).** A program cannot link a crate of rdm. If built-in extensions did, they would come to rely on what a program cannot have.
- **Each can be left out.** A build without one of them still compiles, and the others find out at the call that it is missing.

It has a price: at the boundary, values lose their types. The toolkit for built-in extensions gives them back in one place.

## Rejected

**Letting an extension use the types of another.** It saves turning values into JSON and back. It is also tempting for exactly that reason, so the rule has to be explicit.

## What would reopen this

None was recorded.
