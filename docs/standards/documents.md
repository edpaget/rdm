---
title: Plan documents and statuses
kind: architecture
stages: [plan, implement, review]
scope: ["rdm-{kernel,core,extkit,cli,server}/**", "rdm-ext-*/**"]
reviewers: [correctness, architecture, architectural-fit]
---

### PRINCIPLE-6 — Documents Are YAML Frontmatter + Markdown Body

Every persistent item — roadmaps, phases, tasks, projects — is stored as a markdown file with YAML frontmatter. The `Document<T>` generic wrapper enforces this structure.

- **Frontmatter is typed.** Each item type (`Roadmap`, `Phase`, `Task`) is a struct with `Serialize` and `Deserialize` derives. The YAML frontmatter deserializes into the struct; the markdown body is a separate `String` field.
- **Parse and render are symmetric.** `Document::parse(content)` splits frontmatter from body; `doc.render()` joins them back. Round-tripping preserves content.
- **Every document is read into a generic `Doc`.** `rdm_kernel::doc::Doc` holds the frontmatter as its top-level entries in file order, each kept as its source text, plus the markdown body; it knows no kind and parses no value, and renders a document in rdm's on-disk format back byte for byte.
- **`Document<T>` is a typed view of a `Doc`.** It is parsed from one (`Document::parse`, `Document::from_doc`) and rendered into one (`Document::to_doc`, `Document::render`); the entries `T` does not declare ride along in `Document::unknown`.
- **No derived index exists.** rdm no longer generates `INDEX.md` at all — the `rdm index` command and the per-mutation regeneration it superseded have both been removed ([why](../decisions/no-generated-index.md)). `rdm list --format markdown` produces a browsable snapshot on demand instead.
- **File layout is declared per kind.** `projects/<name>/roadmaps/<slug>/roadmap.md`, `projects/<name>/tasks/<slug>.md` — the path encodes the hierarchy. Each kind's layouts are declared in the kind registry, `rdm_kernel::kind`: each extension declares its kinds' layouts, and the host assembles the registry; core functions resolve, enumerate and classify paths through it, and consumers never construct paths manually.
- **Identity never encodes order.** A document's stem is its identity; a phase's number lives only in its `phase:` field, and nothing derives a number from a stem (the phase kind's legacy alias strips a `phase-<n>-` prefix only to find a bare file).

#### Why

Markdown with YAML frontmatter is human-readable, diff-friendly, and git-native. Typed frontmatter catches schema errors at parse time rather than at use time. A conventional file layout means the filesystem *is* the database — no separate index to keep in sync (INDEX.md was a convenience view, not a source of truth; that framing is what motivated removing it as a generated artifact entirely — see [No generated index](../decisions/no-generated-index.md)).

### PRINCIPLE-7 — Statuses Are Typed Enums

Status types (`PhaseStatus`, `TaskStatus`) are enums with `Display` and `FromStr` implementations. The enum fixes which statuses exist, not how an item moves between them.

- **Kebab-case serialization.** Statuses serialize as `"not-started"`, `"in-progress"`, `"done"` — matching the YAML frontmatter convention. Use `#[serde(rename_all = "kebab-case")]` for consistency.
- **Transitions are guidance.** The intended order is documented, and any status can move to any other. Only the [`reviewed` gate](../specs/review/reviewed-gate.md) refuses a move.
- **`done` and `wont-fix` are called terminal because work ends there,** not because rdm enforces it. An item can leave either.
- **The owner of a kind owns its statuses:** `rdm-ext-roadmaps` those of phases, `rdm-ext-tasks` those of tasks.
- **FromStr errors are actionable.** An invalid status string produces an error message listing all valid options, not just "parse error."

#### Why

With an enum, a misspelled status is refused where it is parsed, and code that handles statuses must handle all of them. Transitions stay open because work does not always move forward: a finished phase turns out to be incomplete, or a declined task is taken up after all. A rule against that would only make people edit the file by hand.
