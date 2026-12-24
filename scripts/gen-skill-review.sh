#!/bin/sh
# Render the canonical review spec into the review skill templates.
#
# `.claude/workflows/lib/review.mjs` is the ONE source of truth for the whole
# review — find → refute → filter → verdict → gate. Its `//| ` literate comment
# lines inside the `review-spec` and `review-gate-spec` regions are the
# skill-renderable prose; this script strips the `//| ` prefix and stamps the
# result between the markers
#
# Mode tags: a prose line may carry an optional per-line mode tag immediately
# after the `//|` prefix.
#
#   //| ...      shared    — rendered in EVERY mode
#   //|code| ... code-only — rendered by --mode code
#   //|plan| ... plan-only — rendered by --mode plan
#
# The tag is recognized only as the literal `code|` or `plan|` immediately after
# `//|`, so shared prose must never begin with that text. One region pair, one
# emitter — there is no second generator.
#
#   <!-- rdm:review-spec:begin ... -->
#   <!-- rdm:review-spec:end -->
#
# in each consumer template.
#
# The rules for writing a plan document are not prose of that kind but data: the
# exported constant `AUTHORING` of the same module, which the review prompts use
# too. `node` prints it, so a mode that needs it fails without node. A
# `{authoring}` line in the plan prose is replaced by it, and `--mode roadmap`
# stamps it alone between
#
#   <!-- rdm:authoring:begin ... -->
#   <!-- rdm:authoring:end -->
#
# Everything outside the markers — the CLI tool
# narrative, the `{proj_flag}` placeholder, model resolution prose — stays
# hand-authored.
#
# Target axis: --target shipped|local (default: shipped).
#
#   shipped — rdm-ext-agent-config/src/templates/skill-{review,plan-review,roadmap}-cli.md,
#             the templates baked into released binaries.
#   local   — this repo's own dogfood skill copies,
#             .claude/skills/{rdm-review,rdm-plan-review,rdm-roadmap}/SKILL.md.
#             Nothing else re-stamps these, so without this target they drift
#             silently behind the canonical source.
#
# `{rdm_bin}` placeholder: any example command in the source using `{rdm_bin}`
# is substituted per target after extraction — `rdm` for --target shipped,
# `./target/debug/rdm` for --target local (this repo's own hard dev-build rule).
# A leftover, unsubstituted `{rdm_bin}` or `{authoring}` literal in generated
# output is an error.
# That substitution is the target's ONLY effect on the rendered prose: both
# targets render the same spec text for a given mode.
#
# Its sibling `scripts/gen-workflow-review.sh` stamps the JS block from the same
# source into the workflow-script consumers.
#
# Usage:
#   scripts/gen-skill-review.sh                              # rewrite consumers in place
#   scripts/gen-skill-review.sh --check                      # exit non-zero on drift
#   scripts/gen-skill-review.sh --mode plan                  # target the plan-review skills
#   scripts/gen-skill-review.sh --target local --mode code   # stamp .claude/skills/rdm-review
#
# Modes:
#   code (default) — consumers: skill-review-cli.md / rdm-review/SKILL.md
#   plan           — consumers: skill-plan-review-cli.md / rdm-plan-review/SKILL.md
#   roadmap        — consumers: skill-roadmap-cli.md / rdm-roadmap/SKILL.md, the
#                    authoring rules alone
#
# Targets: shipped (default) and local, above.
#
# `--check` is what the Rust `workflow_review` tests
# (rdm-cli/tests/workflow_review/generators.rs) run under `cargo nextest run`
# to prove no template was hand-edited out of sync with the source of truth.
# EVERY mode and BOTH targets are `--check`-gated there.

set -eu

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(cd "$SCRIPT_DIR/.." && pwd)

SOURCE="$REPO_ROOT/.claude/workflows/lib/review.mjs"
TEMPLATES="$REPO_ROOT/rdm-ext-agent-config/src/templates"
SKILLS="$REPO_ROOT/.claude/skills"

CHECK=0
MODE=code
TARGET=shipped
while [ $# -gt 0 ]; do
    case "$1" in
        --check) CHECK=1 ;;
        --mode)
            shift
            MODE="${1:-}"
            ;;
        --mode=*) MODE="${1#--mode=}" ;;
        --target)
            shift
            TARGET="${1:-}"
            ;;
        --target=*) TARGET="${1#--target=}" ;;
        *)
            echo "error: unknown argument: $1" >&2
            echo "usage: gen-skill-review.sh [--check] [--mode code|plan|roadmap] [--target shipped|local]" >&2
            exit 2
            ;;
    esac
    shift
done

case "$TARGET" in
    shipped | local) ;;
    *)
        echo "error: unknown target: $TARGET (expected 'shipped' or 'local')" >&2
        exit 2
        ;;
esac

case "$TARGET-$MODE" in
    shipped-code) set -- "$TEMPLATES/skill-review-cli.md" ;;
    shipped-plan) set -- "$TEMPLATES/skill-plan-review-cli.md" ;;
    shipped-roadmap) set -- "$TEMPLATES/skill-roadmap-cli.md" ;;
    local-code) set -- "$SKILLS/rdm-review/SKILL.md" ;;
    local-plan) set -- "$SKILLS/rdm-plan-review/SKILL.md" ;;
    local-roadmap) set -- "$SKILLS/rdm-roadmap/SKILL.md" ;;
    *)
        echo "error: unknown mode: $MODE (expected 'code', 'plan' or 'roadmap')" >&2
        exit 2
        ;;
esac

case "$MODE" in
    roadmap) MARKER=rdm:authoring ;;
    *) MARKER=rdm:review-spec ;;
esac
MARKER_BEGIN="<!-- $MARKER:begin"
MARKER_END="<!-- $MARKER:end -->"

case "$TARGET" in
    shipped) RDM_BIN=rdm ;;
    local) RDM_BIN=./target/debug/rdm ;;
esac

if [ ! -f "$SOURCE" ]; then
    echo "error: canonical review source not found: $SOURCE" >&2
    exit 1
fi

specfile=$(mktemp)
authoringfile=$(mktemp)
trap 'rm -f "$specfile" "$authoringfile"' EXIT INT HUP TERM

# Print the authoring rules, the module's `AUTHORING` constant.
render_authoring() {
    if ! command -v node >/dev/null 2>&1; then
        echo "error: node is required to read the authoring rules from $SOURCE" >&2
        return 1
    fi
    # shellcheck disable=SC2016 # JavaScript, not shell expansions
    node --input-type=module -e '
        import { pathToFileURL } from "node:url";
        const { AUTHORING } = await import(pathToFileURL(process.argv[1]));
        process.stdout.write(`${AUTHORING.grammar}\n\n${AUTHORING.criteria}\n`);
    ' "$SOURCE"
}

case "$MODE" in
    plan | roadmap) render_authoring >"$authoringfile" ;;
esac

# Extract the `//| ` prose from the review-spec region, then the review-gate-spec
# region, in that order. Marker lines are matched only after the "// >>> "
# comment prefix, so an incidental in-region mention cannot truncate extraction.
extract_region() {
    awk -v b=">>> $1:begin" -v e=">>> $1:end" -v mode="$MODE" '
        index($0, b) { inregion = 1; next }
        index($0, e) { inregion = 0 }
        inregion && /^[[:space:]]*\/\/\|/ {
            # Prose lines may be indented (they sit inside object literals).
            # Strip the indent AND the "//|" prefix; what remains may open with a
            # mode tag ("code|" / "plan|"), otherwise the line is shared.
            line = $0
            sub(/^[[:space:]]*\/\/\|/, "", line)
            tag = ""
            if (substr(line, 1, 5) == "code|") { tag = "code"; line = substr(line, 6) }
            else if (substr(line, 1, 5) == "plan|") { tag = "plan"; line = substr(line, 6) }
            if (tag != "" && tag != mode) next
            # Drop the single separating space after the prefix/tag; anything
            # further in is the markdown authors intentional indentation.
            sub(/^ /, "", line)
            print line
        }
    ' "$SOURCE"
}

if [ "$MODE" = roadmap ]; then
    cp "$authoringfile" "$specfile"
else
    {
        extract_region review-spec
        extract_region review-gate-spec
    } | awk -v af="$authoringfile" '
        $0 == "{authoring}" && (getline line < af) > 0 {
            do print line; while ((getline line < af) > 0)
            close(af)
            next
        }
        { print }
    ' >"$specfile"
fi

if [ ! -s "$specfile" ]; then
    echo "error: no spec found in $SOURCE for mode '$MODE'" >&2
    exit 1
fi

# Resolve the `{rdm_bin}` placeholder per target — the one substitution point
# for every current and future example command that uses it.
sed_escaped_bin=$(printf '%s' "$RDM_BIN" | sed 's/[&/\]/\\&/g')
sed -i.bak "s/{rdm_bin}/$sed_escaped_bin/g" "$specfile"
rm -f "$specfile.bak"

# A leftover placeholder means a mode or target case exists with no substitution
# wired for it — fail loudly rather than shipping the literal token into a skill.
if grep -nE '\{(rdm_bin|authoring)\}' "$specfile" >&2; then
    echo "error: unsubstituted placeholder survived generation for mode '$MODE' and target '$TARGET' — wire its substitution value" >&2
    exit 1
fi

# The rendered region is shared byte-for-byte across the shipped cli template
# and this repo's local skill copy, and nothing substitutes placeholders in the
# latter — so it must be free of surface-specific template placeholders. Reject
# rather than ship an unrendered `{proj_flag}` into a generated skill.
if grep -nE '\{proj_flag\}|\{proj_param\}|\{t_[a-z_]+\}' "$specfile" >&2; then
    echo "error: the shared review spec must not contain template placeholders — they cannot render in both the shipped cli template and the local skill" >&2
    exit 1
fi

status=0
for consumer in "$@"; do
    if [ ! -f "$consumer" ]; then
        echo "error: consumer not found: $consumer" >&2
        exit 1
    fi
    if ! grep -q "$MARKER_BEGIN" "$consumer" || ! grep -q "$MARKER_END" "$consumer"; then
        echo "error: consumer $consumer is missing the $MARKER begin/end markers" >&2
        exit 1
    fi

    # Consumer head (through its begin marker) + spec + tail (from end marker on).
    out=$(mktemp)
    awk -v b="$MARKER_BEGIN" -v e="$MARKER_END" -v sf="$specfile" '
        BEGIN { state = 0 }
        state == 0 {
            print
            if (index($0, b)) {
                print ""
                while ((getline line < sf) > 0) print line
                close(sf)
                print ""
                state = 1
            }
            next
        }
        state == 1 {
            if (index($0, e)) { print; state = 2 }
            next
        }
        state == 2 { print }
    ' "$consumer" >"$out"

    if [ "$CHECK" -eq 1 ]; then
        if ! diff -u "$consumer" "$out" >/dev/null 2>&1; then
            echo "DRIFT: $consumer is out of sync with $SOURCE — run scripts/gen-skill-review.sh --mode $MODE --target $TARGET" >&2
            diff -u "$consumer" "$out" >&2 || true
            status=1
        fi
    else
        if diff -q "$consumer" "$out" >/dev/null 2>&1; then
            echo "unchanged: $consumer"
        else
            cp "$out" "$consumer"
            echo "regenerated: $consumer"
        fi
    fi
    rm -f "$out"
done

exit "$status"
