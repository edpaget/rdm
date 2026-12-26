#!/bin/sh
# claude-rdm: the agent binary SlopCodeBench runs in the rdm-equipped image
# (installed as /opt/rdm/bin/claude-rdm), once per checkpoint attempt.
#
# Init. On the first call in a container it initializes the plan repo at
# $RDM_ROOT, so each problem (one container) starts with a fresh plan repo
# that its later checkpoints reuse. Right after `rdm init`, when
# $RDM_SCBENCH_MODELS is non-empty (the arm's `models` table, rendered as a
# [models] TOML document and validated at manifest load), it appends that
# document to the plan repo's rdm.toml. It does so before any `rdm config
# set`, which rewrites rdm.toml through rdm's own config (keeping [models])
# and records the final bytes for the commit; a raw append after it would
# make `rdm commit` refuse. When $RDM_SCBENCH_VERIFY is set (the
# arm's config.dispatch.verify, else the manifest's [rdm] verify) it also sets
# that command as the plan repo's dispatch.verify. Then it applies every
# non-empty `key=value` line of $RDM_SCBENCH_CONFIG (the arm's other config
# overrides, split on the first =) with `rdm config set`, so rdm validates
# each value itself; a line without = stops the wrapper before init, so
# before claude runs.
# Last it commits init's files, the models table, the gate and the overrides
# as the plan repo's first commit. Only the first call does this, so a later
# checkpoint or a resume never overwrites them.
#
# Ceiling. Claude Code's print mode stops background tasks (subagents,
# Workflows) 10 minutes after the last turn. Unless the caller set it, the
# wrapper raises CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS to 2 h for the rdm arms.
#
# Settle check. The checkpoint's phase is the highest-numbered phase of
# $RDM_ROADMAP, numbered above the highest phase before this checkpoint (the
# baseline, kept under $TMPDIR across SlopCodeBench's own --continue retry).
# It has settled when its status is done, blocked or wont-fix. The phase
# status, read through rdm, is the only thing that decides.
#
# With RDM_SCBENCH_ROADMAP_PER=checkpoint (default problem) the checkpoint has
# a roadmap of its own instead, and $RDM_ROADMAP is not used. This is the
# settle rule of bench/scbench/README.md#roadmap-arm: the baseline file holds
# the slugs of all earlier roadmaps, one per line, and every phase of every
# other roadmap is the checkpoint's. It has settled when one of them is
# blocked, or when there is at least one and all are done or wont-fix. A
# listing that fails settles nothing; when the one for the baseline fails, the
# wrapper exits before claude runs.
#
# Resume loop. It runs claude with SlopCodeBench's arguments. While the
# checkpoint has not settled, it resumes the same session up to
# $RDM_RESUME_MAX times (default 6; 0 disables): every argument before --,
# with --continue added unless present, then -- and a fixed continuation
# prompt. It exits with the last claude's status. With a roadmap per
# checkpoint, $RDM_RESUME_MAX bounds the resumes since the last newly done
# phase, so a roadmap with more phases gets more of them.
#
# Export. After every claude exit, resumes included, it tars the plan repo,
# working tree and .git, to a new, counting-up name under
# $HOME/.claude/$RDM_PLAN_EXPORT_SUBDIR. That directory lies under the Claude
# trace directory SlopCodeBench copies new files from after each checkpoint,
# so each export lands in the checkpoint it was written during; the runner
# reads the greatest name back (README.md § "Full-lane arm"). With a roadmap
# per checkpoint, <n>.baseline beside <n>.tar holds the baseline's slugs, and
# the runner takes the checkpoint's own roadmaps from it. An export failure is
# reported on stderr and never changes claude's exit status.
#
# Stdout. SlopCodeBench parses stdout as stream-json, so stdout carries only
# claude's stream; everything the wrapper and rdm print goes to stderr.
set -eu

RDM_RESUME_MAX="${RDM_RESUME_MAX:-6}"
case "$RDM_RESUME_MAX" in
    '' | *[!0-9]*)
        echo "claude-rdm: RDM_RESUME_MAX=$RDM_RESUME_MAX is not a non-negative integer; not resuming" >&2
        RDM_RESUME_MAX=0
        ;;
esac
RDM_SCBENCH_ROADMAP_PER="${RDM_SCBENCH_ROADMAP_PER:-problem}"
case "$RDM_SCBENCH_ROADMAP_PER" in
    problem | checkpoint) ;;
    *)
        echo "claude-rdm: RDM_SCBENCH_ROADMAP_PER=$RDM_SCBENCH_ROADMAP_PER is neither problem nor checkpoint" >&2
        exit 2
        ;;
esac
export CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS="${CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS:-7200000}"

# Walks the non-empty lines of $RDM_SCBENCH_CONFIG, each split on its first
# =; a line without = fails the wrapper. With `set`, applies each line with
# `rdm config set`; with `check`, only checks them.
config_lines() {
    while IFS= read -r line; do
        [ -n "$line" ] || continue
        case "$line" in
            *=*) ;;
            *)
                echo "claude-rdm: malformed RDM_SCBENCH_CONFIG line (want key=value): $line" >&2
                exit 2
                ;;
        esac
        if [ "$1" = set ]; then
            rdm --root "$RDM_ROOT" config set "${line%%=*}" "${line#*=}" >&2
        fi
    done <<EOF
${RDM_SCBENCH_CONFIG:-}
EOF
}

if [ ! -d "$RDM_ROOT/.git" ]; then
    # Checked before init, so a malformed line never leaves an initialized
    # plan repo that a retry would take as set up.
    config_lines check
    rdm --root "$RDM_ROOT" init --default-project "$RDM_PROJECT" >&2
    if [ -n "${RDM_SCBENCH_MODELS:-}" ]; then
        printf '\n%s\n' "$RDM_SCBENCH_MODELS" >>"$RDM_ROOT/rdm.toml"
    fi
    if [ -n "${RDM_SCBENCH_VERIFY:-}" ]; then
        rdm --root "$RDM_ROOT" config set dispatch.verify "$RDM_SCBENCH_VERIFY" >&2
    fi
    config_lines set
    rdm --root "$RDM_ROOT" commit -m "chore(bench): initialize plan repo" >&2
fi

# Writes the checkpoint's baseline to $1, in the mode that has one of slugs.
# After a failure no file is left: a cut-off list would make earlier roadmaps
# look new.
export_baseline() {
    [ "$RDM_SCBENCH_ROADMAP_PER" = checkpoint ] || return 0
    printf '%s\n' "$earlier" >"$1" && return 0
    rm -f "$1"
    echo "claude-rdm: baseline export failed" >&2
}

# Tars the plan repo to the next export name, with the baseline beside it;
# never fails the wrapper.
export_plan() {
    dir="$HOME/.claude/$RDM_PLAN_EXPORT_SUBDIR"
    mkdir -p "$dir" &&
        n=$(find "$dir" -name '*.tar' | wc -l) &&
        name=$(printf '%06d' $((n + 1))) &&
        export_baseline "$dir/$name.baseline" &&
        tar -C "$RDM_ROOT" -cf "$dir/$name.tar" . >&2 ||
        echo "claude-rdm: plan repo export failed" >&2
}

# Prints "<number> <status>" of each phase of roadmap $1; fails when rdm does.
phase_rows() {
    json=$(rdm --root "$RDM_ROOT" phase list --roadmap "$1" \
        --project "$RDM_PROJECT" --format json) || return 1
    printf '%s\n' "$json" | awk '
        {
            line = $0
            while (match(line, /"(number|status)"[[:space:]]*:[[:space:]]*("[^"]*"|[0-9]+)/)) {
                m = substr(line, RSTART, RLENGTH)
                line = substr(line, RSTART + RLENGTH)
                v = m
                sub(/^"[a-z]+"[[:space:]]*:[[:space:]]*/, "", v)
                gsub(/"/, "", v)
                if (m ~ /^"number"/) {
                    cur = v + 0
                    seen = 1
                } else if (seen) {
                    print cur, v
                }
            }
        }'
}

# Prints "<number> <status>" of $RDM_ROADMAP's highest-numbered phase, or
# nothing when rdm fails (no roadmap yet) or there are no phases.
current_phase() {
    phase_rows "$RDM_ROADMAP" | awk '
        !seen || $1 + 0 >= max { max = $1 + 0; status = $2; seen = 1 }
        END { if (seen) print max, status }'
}

# Prints the slug of every roadmap; fails when rdm does.
roadmap_slugs() {
    json=$(rdm --root "$RDM_ROOT" roadmap list --project "$RDM_PROJECT" \
        --format json) || return 1
    printf '%s\n' "$json" | awk '
        {
            line = $0
            while (match(line, /"slug"[[:space:]]*:[[:space:]]*"[^"]*"/)) {
                v = substr(line, RSTART, RLENGTH)
                line = substr(line, RSTART + RLENGTH)
                sub(/^"slug"[[:space:]]*:[[:space:]]*"/, "", v)
                sub(/"$/, "", v)
                print v
            }
        }'
}

# Prints the slugs of the roadmaps this checkpoint made: those that $earlier
# does not hold.
own_roadmaps() {
    slugs=$(roadmap_slugs) || return 1
    for slug in $slugs; do
        printf '%s\n' "$earlier" | grep -Fxq -- "$slug" || printf '%s\n' "$slug"
    done
}

# Prints phase_rows of every roadmap in $own; fails when one listing does.
own_phases() {
    for slug in $own; do
        phase_rows "$slug" || return 1
    done
}

# True when the checkpoint's phase has settled; sets state for the messages
# either way.
phase_settled() {
    cur=$(current_phase)
    state="phase none is missing"
    [ -n "$cur" ] || return 1
    [ "${cur%% *}" -gt "$baseline" ] || return 1
    state="phase ${cur%% *} is ${cur#* }"
    case "${cur#* }" in
        done | blocked | wont-fix) return 0 ;;
    esac
    return 1
}

# True when the checkpoint's own roadmap has settled; sets state for the
# messages, own to the checkpoint's roadmaps and landed to its done phases.
roadmap_settled() {
    state="the checkpoint's phases could not be read"
    landed=0
    own=$(own_roadmaps) || return 1
    rows=$(own_phases) || return 1
    state="no phase yet"
    [ -n "$rows" ] || return 1
    counts=$(printf '%s\n' "$rows" | awk '
        $2 == "done" { landed++ }
        $2 == "blocked" { parked++ }
        $2 != "done" && $2 != "wont-fix" { open++ }
        END { print landed + 0, NR, (parked || !open) ? "yes" : "no" }')
    landed=${counts%% *}
    counts=${counts#* }
    state="$landed/${counts% *} phases landed"
    [ "${counts#* }" = yes ]
}

checkpoint_settled() {
    case "$RDM_SCBENCH_ROADMAP_PER" in
        checkpoint) roadmap_settled ;;
        *) phase_settled ;;
    esac
}

# Scan the incoming arguments before --: a --continue there is
# SlopCodeBench's own retry of this checkpoint attempt.
has_sep=0
has_continue=0
for a in "$@"; do
    if [ "$a" = -- ]; then
        has_sep=1
        break
    fi
    if [ "$a" = --continue ]; then
        has_continue=1
    fi
done

base_file="${TMPDIR:-/tmp}/claude-rdm.baseline"
if [ "$RDM_SCBENCH_ROADMAP_PER" = checkpoint ]; then
    # The checkpoints of a problem share this file. An earlier one's must not
    # outlive a listing that fails here: a --continue retry would reuse it and
    # count that checkpoint's roadmap as this one's.
    if [ "$has_continue" -eq 0 ]; then
        rm -f "$base_file"
    fi
    if [ ! -f "$base_file" ]; then
        slugs=$(roadmap_slugs) || {
            echo "claude-rdm: cannot list the roadmaps before the checkpoint; not running claude" >&2
            exit 1
        }
        printf '%s\n' "$slugs" >"$base_file"
    fi
    # Read once: the session may empty $TMPDIR, and what settles the
    # checkpoint must be what is exported.
    earlier=$(cat "$base_file")
else
    if [ "$has_continue" -eq 0 ] || [ ! -f "$base_file" ]; then
        cur=$(current_phase)
        baseline=${cur%% *}
        printf '%s\n' "${baseline:-0}" >"$base_file"
    fi
    baseline=$(cat "$base_file")
    case "$baseline" in
        '' | *[!0-9]*) baseline=0 ;;
    esac
fi

status=0
claude "$@" || status=$?
export_plan

# The resume arguments: every argument before --, --continue first unless
# present. Each resume adds -- and the continuation prompt.
count=$#
seen_sep=0
for a in "$@"; do
    if [ "$a" = -- ]; then
        seen_sep=1
    fi
    if [ "$seen_sep" -eq 0 ]; then
        set -- "$@" "$a"
    fi
done
shift "$count"
if [ "$has_continue" -eq 0 ]; then
    set -- --continue "$@"
fi

# What every continuation prompt says, whatever the checkpoint's phases are.
stopped="Any background task, subagent or Workflow that process was running \
was stopped when it exited, and no result or notification from it will arrive."
follow="Keep following every rule and step of this session's first prompt."
carry_on="redo in the foreground any step whose result you never received, and \
carry on from there. Do not end a turn while a background task you started is \
still running; wait for its result first. If the first prompt's rules tell you \
to stop, end with the same one-line summary."

# Prints the continuation prompt for the checkpoint as checkpoint_settled last
# found it.
resume_prompt() {
    if [ "$RDM_SCBENCH_ROADMAP_PER" = problem ]; then
        printf '%s' "Continue this SlopCodeBench checkpoint. Your previous \
claude process exited before the checkpoint settled: its phase of roadmap \
\`$RDM_ROADMAP\` has not reached \`done\`, \`blocked\` or \`wont-fix\`. \
$stopped This is the same checkpoint: if you already created its phase, do not \
create another. $follow Check where the checkpoint stands with \`rdm phase \
list --roadmap $RDM_ROADMAP --project $RDM_PROJECT --format json\` and the \
phase's plans and reviews, $carry_on"
        return
    fi
    if [ -n "$own" ]; then
        names=
        for slug in $own; do
            names="$names \`$slug\`"
        done
        where="You already made its roadmap,$names: do not make another. If its \
phases are not all created yet, finish the planning step first."
    else
        where="No roadmap for it was found. Check with \`rdm roadmap list \
--project $RDM_PROJECT\` whether you made one: if so, use it and do not make \
another; if not, go on with the planning step."
    fi
    printf '%s' "Continue this SlopCodeBench checkpoint. Your previous claude \
process exited before the checkpoint settled: its roadmap still has open \
phases, or none yet. $stopped This is the same checkpoint. $where $follow \
Check where the checkpoint stands with \`rdm phase list --roadmap <its \
roadmap> --project $RDM_PROJECT --format json\` and the phases' plans and \
reviews, $carry_on"
}

k=0
own=
landed=0
most_landed=0
capped="$RDM_RESUME_MAX resume(s)"
if [ "$RDM_SCBENCH_ROADMAP_PER" = checkpoint ]; then
    capped="$capped without a newly landed phase"
fi
while ! checkpoint_settled; do
    # Only roadmap_settled sets landed, so elsewhere one cap covers the whole
    # checkpoint.
    if [ "$landed" -gt "$most_landed" ]; then
        most_landed=$landed
        k=0
    fi
    if [ "$has_sep" -eq 0 ]; then
        echo "claude-rdm: $state; no -- in the arguments, not resuming" >&2
        break
    fi
    if [ "$k" -ge "$RDM_RESUME_MAX" ]; then
        echo "claude-rdm: checkpoint not settled after $capped" >&2
        break
    fi
    k=$((k + 1))
    echo "claude-rdm: $state; resuming ($k/$RDM_RESUME_MAX)" >&2
    status=0
    claude "$@" -- "$(resume_prompt)" || status=$?
    export_plan
done
exit "$status"
