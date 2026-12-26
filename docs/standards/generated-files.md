---
title: Generated files
kind: practice
stages: [plan, implement, review]
scope: [".claude/{skills,workflows}/**", ".agents/skills/**", "plugins/rdm/**", "rdm-ext-agent-config/**", "rdm-cli/tests/cli_snapshots/**", "scripts/**"]
---

### GEN-1 — A generated file is never edited by hand

Change its source, run its generator, and commit both together. A comment counts as a change, because it changes the bytes of every copy.

Run every row whose source changed, from the top down. An edit to `review.mjs` can need each of the first six but the second.

| Source | Command | Output |
|---|---|---|
| `.claude/workflows/lib/{review,plan-review,sweep}.mjs` | `scripts/gen-workflow-review.sh` | The two review workflows and the sweep, with their embedded and plugin copies |
| `.claude/workflows/lib/{estimate,backlog,document}.mjs` | `scripts/gen-workflow-{estimate,backlog,document}.sh` | The workflow of that name, with its embedded and plugin copies |
| The spec prose (`//\|` lines) and `AUTHORING` in `review.mjs` | `scripts/gen-skill-review.sh`, once for each `--mode` (`code`, `plan`, `roadmap`) and `--target` (`shipped`, `local`) | The marked blocks of the skill templates and of the local skills |
| `rdm-ext-agent-config/src/templates/codex/`, and the modules the Codex runtime packages: `lib/{review,plan-review,estimate}.mjs`, `scripts/rdm-codex.mjs`, `scripts/lib/codex-{process,runtime,runtime-estimate,runtime-state}.mjs` | `sh scripts/gen-codex-skills.sh && rm -r .agents/rdm-runtime` | `.agents/skills/` and the `codex-runtime` templates |
| Any template the plugin ships | `env -u RDM_ROOT -u RDM_PROJECT cargo run -q --bin rdm -- agent-config claude --plugin --out plugins/rdm` | `plugins/rdm/` |
| Anything `rdm agent-config claude --skills` emits | `cargo test -p rdm-ext-agent-config regenerate_raw_skills_baseline -- --ignored` | The raw-skills baseline |
| CLI output | `cargo insta test -p rdm-cli --test cli_snapshots --review` | The snapshots |

- **Some files are generated in part.** In a workflow or a skill with marker comments, only the text between the markers is generated. The rest is edited by hand.
- **The `gen-workflow-*` and `gen-skill-review` scripts take `--check`,** which writes nothing and fails when an output is out of date. `cargo nextest run` makes the same comparison for every row.
- **Snapshots are read before they are accepted.** [Accepting a change in CLI output](../guides/dev-harnesses.md#accepting-a-change-in-cli-output) gives the commands.

#### Why

The next run of the generator overwrites a hand edit, and until then the copy differs from its source. When both are committed together, every commit passes the tests that compare them.
