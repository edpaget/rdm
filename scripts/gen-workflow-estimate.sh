#!/bin/sh
# Stamp the estimate-core block into every workflow-script consumer, then sync
# each consumer's embedded rdm-ext-agent-config/src/templates/workflows/ copy and its
# checked-in plugins/rdm/workflows/ copy to match.
#
# The Claude Code Workflow runtime cannot import/require a helper module (proven
# by the P1 import spike — see docs/workflow-schemas.md § "Import spike"), so the
# shared estimate orchestration is kept single-source in
# `.claude/workflows/lib/estimate.mjs` (the canonical estimate source) and copied
# VERBATIM into each consumer between matching marker comments. Edit the lib,
# then run this script.
#
# The embedded copy under `rdm-ext-agent-config/src/templates/workflows/` — what
# `include_str!` ships into `rdm agent-config claude --skills`/`--plugin` — AND
# the checked-in plugin-tree copy under `plugins/rdm/workflows/` are both kept
# in sync with the `.claude/workflows/rdm-wf-estimate.js` consumer this script
# writes, as a whole-file copy, in the same run. There is no separate
# regeneration step for either. (The rest of `plugins/rdm/` — skill markdown,
# the manifest — still needs its own `agent-config claude --plugin` run; see
# docs/plugin-distribution.md.)
#
# Usage:
#   scripts/gen-workflow-estimate.sh           # rewrite consumers in place
#   scripts/gen-workflow-estimate.sh --check   # exit non-zero if anything drifted
#
# The `--check` mode is what `cargo nextest run` uses
# (rdm-cli/tests/workflow_passes/estimate.rs `estimate::generator_in_sync`, plus a
# scratch-tree drift → red → heal control) to prove no consumer or embedded copy
# was hand-edited out of sync with the source of truth.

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

# The list of consumers that embed the block. Add new consumers here — they are
# kept in sync automatically. autopilot (now the prose `rdm-autopilot` skill,
# not a workflow script) invokes the real `rdm-wf-estimate` Workflow directly
# via the Workflow tool for its estimate pre-pass, rather than reusing a stamped
# copy of this block — so it is not a consumer here.
stamp_block \
    "$WORKFLOWS_DIR/lib/estimate.mjs" \
    'estimate-core:begin' \
    'estimate-core:end' \
    "$CHECK" \
    "$WORKFLOWS_DIR/rdm-wf-estimate.js" || status=1

sync_full_copy \
    "$WORKFLOWS_DIR/rdm-wf-estimate.js" \
    "$EMBEDDED_DIR/rdm-wf-estimate.js" \
    "$CHECK" || status=1

sync_full_copy \
    "$WORKFLOWS_DIR/rdm-wf-estimate.js" \
    "$PLUGIN_DIR/rdm-wf-estimate.js" \
    "$CHECK" || status=1

exit "$status"
