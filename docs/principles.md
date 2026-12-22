# Architectural Principles

The principles are now guidance documents in [`docs/guidance/`](guidance/), where former section *n* is `PRINCIPLE-n`:

| Section | Principle | Document |
|---|---|---|
| 1 | Core Is the Source of Truth | [`guidance/layering.md`](guidance/layering.md) |
| 2 | Interaction Layers Are Thin Adapters | [`guidance/adapters.md`](guidance/adapters.md) |
| 3 | I/O Lives Behind the Store Trait | [`guidance/layering.md`](guidance/layering.md) |
| 4 | Tests Observe Behavior; Be Honest About Gaps | [`guidance/testing.md`](guidance/testing.md) |
| 5 | Matchable Error Enums in Core | [`guidance/errors.md`](guidance/errors.md) |
| 6 | Documents Are YAML Frontmatter + Markdown Body | [`guidance/documents.md`](guidance/documents.md) |
| 7 | Status Enums Encode Valid Transitions | [`guidance/documents.md`](guidance/documents.md) |
| 8 | Public API Is Fully Documented | [`guidance/api-docs.md`](guidance/api-docs.md) |
| 9 | Module Public API via Re-exports | [`guidance/crate-exports.md`](guidance/crate-exports.md) |
| 10 | No Unsafe Without Safety Comments | [`guidance/unsafe.md`](guidance/unsafe.md) |
| 11 | Content Negotiation at the HTTP Boundary | [`guidance/http.md`](guidance/http.md) |
| 12 | Workspace Dependency Management | [`guidance/dependencies.md`](guidance/dependencies.md) |
| 13 | Conventional Commits and Changelogs | [`guidance/commits.md`](guidance/commits.md) |
| 14 | No Guards Verifying Something Else Is Still True | [`guidance/testing.md`](guidance/testing.md) |
| 15 | Acceptance Criteria Are Satisfiable from the Artifacts | [`guidance/acceptance-criteria.md`](guidance/acceptance-criteria.md) |
| 16 | Nothing Is Built for the rdm Repo Alone | [`guidance/shipping.md`](guidance/shipping.md) |

`rdm guidance show` prints the ones that apply to a stage and a path: see [Guidance documents](guidance.md).
