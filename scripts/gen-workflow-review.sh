#!/bin/sh
# Stamp the review-refute-fix, plan-review-driver and standards-sweep blocks into every
# workflow-script consumer, then sync each consumer's embedded
# rdm-ext-agent-config/src/templates/workflows/ copy and its checked-in
# plugins/rdm/workflows/ copy to match.
#
# The Claude Code Workflow runtime cannot import/require a helper module
# (see docs/decisions/shared-logic-is-copied-into-scripts.md), so the
# shared review pipeline is kept single-source in
# `.claude/workflows/lib/review.mjs` (the canonical review source) and copied
# VERBATIM into each consumer between matching marker comments. The standalone
# plan-review workflow's driver (argument parsing + dependency-injected
# orchestration) is likewise kept single-source in
# `.claude/workflows/lib/plan-review.mjs` and copied verbatim into its
# `plan-review-driver` block, and the engine of the sweep over existing code in
# `.claude/workflows/lib/sweep.mjs`, copied into the `standards-sweep` block of its
# workflow. Edit a lib, then run this script. Its sibling
# `scripts/gen-skill-review.sh` renders the review pipeline's `//|` spec prose
# from the SAME review.mjs source into the shipped review skill templates.
#
# The embedded copies under `rdm-ext-agent-config/src/templates/workflows/` — what
# `include_str!` ships into `rdm agent-config claude --skills`/`--plugin` — AND
# the checked-in plugin-tree copies under `plugins/rdm/workflows/` are both
# kept in sync with the `.claude/workflows/` consumers this script writes, as a
# whole-file copy, in the same run. There is no separate regeneration step for
# either. (The rest of `plugins/rdm/` — skill markdown, the manifest — still
# needs its own `agent-config claude --plugin` run; see docs/standards/generated-files.md.)
#
# Usage:
#   scripts/gen-workflow-review.sh           # rewrite consumers in place
#   scripts/gen-workflow-review.sh --check   # exit non-zero if anything drifted
#
# The `--check` mode is what the Rust `workflow_review` tests
# (rdm-cli/tests/workflow_review/generators.rs) run under `cargo nextest run`
# to prove no consumer or embedded copy was hand-edited out of sync with the
# source of truth.

set -eu

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(cd "$SCRIPT_DIR/.." && pwd)

# shellcheck disable=SC1091
. "$REPO_ROOT/scripts/lib/gen-workflow-block.sh"

WORKFLOWS_DIR="$REPO_ROOT/.claude/workflows"
EMBEDDED_DIR="$REPO_ROOT/rdm-ext-agent-config/src/templates/workflows"
PLUGIN_DIR="$REPO_ROOT/plugins/rdm/workflows"

# Detect --check from the ORIGINAL args.
CHECK=0
if [ "${1:-}" = "--check" ]; then
    CHECK=1
fi

status=0

# The list of workflow-script consumers that embed the review-refute-fix
# block. Add new consumers here — they are kept in sync automatically. Engine
# scripts carry the `rdm-wf-` prefix that distinguishes them from the
# `rdm-*` skill front doors.
stamp_block \
    "$WORKFLOWS_DIR/lib/review.mjs" \
    'review-refute-fix:begin' \
    'review-refute-fix:end' \
    "$CHECK" \
    "$WORKFLOWS_DIR/rdm-wf-review-refute-fix.js" \
    "$WORKFLOWS_DIR/rdm-wf-plan-review.js" \
    "$WORKFLOWS_DIR/rdm-wf-standards-sweep.js" || status=1

# rdm-wf-plan-review.js additionally embeds the plan-review driver block.
stamp_block \
    "$WORKFLOWS_DIR/lib/plan-review.mjs" \
    'plan-review-driver:begin' \
    'plan-review-driver:end' \
    "$CHECK" \
    "$WORKFLOWS_DIR/rdm-wf-plan-review.js" || status=1

# rdm-wf-standards-sweep.js additionally embeds the engine of the sweep.
stamp_block \
    "$WORKFLOWS_DIR/lib/sweep.mjs" \
    'standards-sweep:begin' \
    'standards-sweep:end' \
    "$CHECK" \
    "$WORKFLOWS_DIR/rdm-wf-standards-sweep.js" || status=1

# Sync every consumer this script writes into its embedded
# rdm-ext-agent-config/src/templates/workflows/ copy and its checked-in
# plugins/rdm/workflows/ copy.
for basename in rdm-wf-review-refute-fix.js rdm-wf-plan-review.js rdm-wf-standards-sweep.js; do
    sync_full_copy \
        "$WORKFLOWS_DIR/$basename" \
        "$EMBEDDED_DIR/$basename" \
        "$CHECK" || status=1
    sync_full_copy \
        "$WORKFLOWS_DIR/$basename" \
        "$PLUGIN_DIR/$basename" \
        "$CHECK" || status=1
done

exit "$status"
