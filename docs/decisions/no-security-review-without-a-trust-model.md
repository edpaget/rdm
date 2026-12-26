# No security review without a trust model

| | |
|---|---|
| **Decided** | 2026-12-25 |

## Decision

The security of a project is reviewed only when the project says whom it trusts, in a guidance document marked as its trust model. Without one no security reviewer runs, and a finding of any other reviewer that depends on an attacker holds nothing back. The review says so. [Trust model](../specs/review/guidance-documents.md#trust-model) describes the mark and its effect.

## Why

Whether a weakness matters depends on who could use it. A reviewer that is not told whom the project trusts has to assume that nobody is. It then reports attacks by the project's own people, and each of them costs a refuter, a fix and another round of review. Whether such a finding is right cannot be decided from the code.

- **The mark is explicit.** A premise can state any fact. Guessing from its title or its text which one is about trust would sometimes be wrong, and nobody would see it.
- **The review says what it left out,** so that an approval is not read as a statement about security.
- **A caller that does not say is not taken to mean "none".** A list that could not be read must not turn the security review off.

The price is that a weakness which would matter whoever is trusted, such as a password in a committed file, is not reported either until the project has a trust model. Writing one is short work, and rdm has a starter for it.

## Rejected

**Assuming that nobody is trusted.** This is what produced the findings that nobody could decide.

**A trust model built into rdm.** Projects differ in whom they trust, and a wrong assumption would hide real weaknesses.

## What would reopen this

None was recorded.
