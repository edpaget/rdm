---
name: rdm-roadmap
description: Create or refine an rdm roadmap with ordered, independently reviewable phases before implementation.
---

# Roadmap authoring

Use the shell and ordinary file-reading tools. Commands below use the configured `RDM_BIN` or an installed `rdm`; follow repository bootstrap instructions when developing rdm itself. Carry the same `RDM_ROOT`, `RDM_PROJECT`, and stable `RDM_SESSION` into every shell call. Replace placeholders before execution.

Read related work before writing:

```bash
"${RDM_BIN:-rdm}" roadmap list --project rdm
"${RDM_BIN:-rdm}" search <topic> --project rdm
"${RDM_BIN:-rdm}" tag list --project rdm
```

Capture the user's intended outcome, boundaries, dependencies, and observable acceptance criteria. Order phases to deliver a usable vertical slice early. Keep unrelated work separate. Discuss material scope decisions before creating them.

Before writing phases, read the project's rules for the files and directories the roadmap will touch, repeating `--path`:

```bash
"${RDM_BIN:-rdm}" guidance show --stage plan --path <path> --project rdm
```

Read the whole output and follow it; do not restate it in the roadmap or its phases. No document printed means none applies; if the command fails, go on without it and say so in the report.

Create through the CLI, with meaningful tags on the roadmap and each phase:

```bash
"${RDM_BIN:-rdm}" roadmap create <slug> --title "Title" --body "Intent and scope" --tags <topic> --no-edit --project rdm
"${RDM_BIN:-rdm}" phase create <bare-slug> --number 1 --roadmap <slug> --title "Title" --body "Work and acceptance criteria" --tags <topic> --no-edit --project rdm
```

A phase slug is its file name (`<slug>.md`); its number is only the `phase:` field, so never prefix `phase-N-`. Insert mid-sequence with `phase create --number <n>`, reorder with `phase renumber <stem> --to <n>` or `--order <stem>...`, and divide an oversized phase with `phase split <stem> --slug <new> --title "..." --body "..."`; none renames a file. On update, `--body` replaces the whole body and stdin is ignored; `--tags` replaces all tags, so preserve existing ones. Never edit plan files directly. Validate any `rdm:` links with `rdm link check --on <ref>`, using the same binary and project.

Inspect `"${RDM_BIN:-rdm}" status`, then `"${RDM_BIN:-rdm}" commit -m "docs(plan): describe roadmap changes"`. These commands take no project flag and commit only this session's changes. Do not use `--all` to work around a missing session identity.

Hand the plan to an independent human or a working plan-review host. Codex phase-one support does not provide `rdm-plan-review`; author self-checks are not an independent review and do not authorize implementation. Report exact roadmap/phase references and remaining decisions.


