#!/bin/sh
# Stamp the document-core block into its workflow-script consumer, then sync
# the consumer's embedded rdm-ext-agent-config/src/templates/workflows/ copy and its
# checked-in plugins/rdm/workflows/ copy to match.
#
# The Claude Code Workflow runtime cannot import/require a helper module (proven
# by the P1 import spike — see docs/workflow-schemas.md § "Import spike"), so the
# pure decision logic for the documentation-draft generator is kept
# single-source in `.claude/workflows/lib/document.mjs` (the canonical source)
# and copied VERBATIM into `rdm-wf-document.js` between matching marker
# comments. Edit the lib, then run this script.
#
# The embedded copy under `rdm-ext-agent-config/src/templates/workflows/` — what
# `include_str!` ships into `rdm agent-config claude --skills`/`--plugin` — AND
# the checked-in plugin-tree copy under `plugins/rdm/workflows/` are both kept
# in sync with the `.claude/workflows/rdm-wf-document.js` consumer this script
# writes, as a whole-file copy, in the same run. There is no separate
# regeneration step for either. (The rest of `plugins/rdm/` — skill markdown,
# the manifest — still needs its own `agent-config claude --plugin` run; see
# docs/plugin-distribution.md.)
#
# Usage:
#   scripts/gen-workflow-document.sh           # rewrite the consumer in place
#   scripts/gen-workflow-document.sh --check   # exit non-zero if anything drifted
#
# `--check` runs under `cargo nextest run` as
# rdm-cli/tests/workflow_passes/document.rs `document::generator_in_sync`, with a
# scratch-tree drift → red → heal control (`document::generator_drift_detected_then_healed`).
# Run it by hand after editing lib/document.mjs to confirm the consumer and both
# its embedded and plugin copies are in sync with the source of truth.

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

stamp_block \
    "$WORKFLOWS_DIR/lib/document.mjs" \
    'document-core:begin' \
    'document-core:end' \
    "$CHECK" \
    "$WORKFLOWS_DIR/rdm-wf-document.js" || status=1

sync_full_copy \
    "$WORKFLOWS_DIR/rdm-wf-document.js" \
    "$EMBEDDED_DIR/rdm-wf-document.js" \
    "$CHECK" || status=1

sync_full_copy \
    "$WORKFLOWS_DIR/rdm-wf-document.js" \
    "$PLUGIN_DIR/rdm-wf-document.js" \
    "$CHECK" || status=1

exit "$status"
