# Refuter-precision corpus

Refuter precision is measured by replaying historical findings. The pool of
findings comes from Claude Code's Workflow transcripts, which age out of
`~/.claude/projects`. Two repository-only `rdm-measure` commands turn them into
a corpus:

1. `archive-transcripts` copies every session that holds Workflow runs into a
   durable archive.
2. `mine-refuter-corpus --corpus precision` mines that archive into one item
   per refute record, joined to its review and its disposition.

Both the archive and the corpus are local artifacts. They hold other projects'
code, plans and paths, so they live outside this repository and are never
committed.

**Findings are replayed under the contract they were recorded with.** The corpus holds
one severity-graded finding with one `refuted` verdict for each refuter call. Since a
finding has a `kind` and its refuter answers for several at once, new reviews of either
mode add nothing: the miner skips such a call as `bundled-verdicts`.

Next step: `label-refuter-corpus` labels the corpus with a stronger judge,
calibrated on its dispositioned findings; see
[refuter-precision.md](refuter-precision.md).

## Procedure

Run from this checkout, with no Workflow running. A session that is still
running is archived at its partial state. The next archive brings its
transcripts up to date, but not the sidecar of a run that was still going,
which is rewritten rather than appended to.

```sh
cargo build
slug() { printf '%s' "$1" | tr -c 'A-Za-z0-9' '-'; }
EXCLUDE="$(slug "$HOME/Projects/chance-time")"

cargo run -q -p rdm-devtools --bin rdm-measure -- archive-transcripts \
  --from ~/.claude/projects --to ~/rdm-transcript-archive \
  --exclude-project-slug "$EXCLUDE"

mkdir -p ~/rdm-bench
cargo run -q -p rdm-devtools --bin rdm-measure -- mine-refuter-corpus --corpus precision \
  --root ~/rdm-transcript-archive --rdm-bin "$PWD/target/debug/rdm" \
  --exclude-project-slug "$EXCLUDE" \
  --fallback-project "$(slug "$HOME/Projects/bowling-app")=bowling-app" \
  --fallback-project "$(slug "$HOME/Projects/editor-project")=editor-project" \
  --out ~/rdm-bench/refuter-precision.jsonl
head -1 ~/rdm-bench/refuter-precision.jsonl
```

Re-run `archive-transcripts` whenever you like. It never deletes a file, so
the archive grows and keeps sessions that `~/.claude/projects` has since
dropped. It replaces an archived file only when the source has grown, that is,
when it starts with exactly the archived bytes and goes on after them. Its
stderr line counts the sessions archived (new and already present), the files
copied, the files updated because they had grown, the files kept, and the kept
files whose size differs from the source. Re-mining the same archive gives a
byte-identical corpus.

With `--all-sessions` it also archives the sessions that hold no Workflow run.
This corpus does not need them.

## Who can read the archive

A transcript holds whatever its session read, so on Unix the archive command
lets only the owner read what it writes: every file it copies or brings up to
date gets mode 0600, whatever the mode of the source or of the archived file,
and every directory it creates gets 0700. It does not change the mode of
anything else, so files and directories that were in the archive before keep
theirs. To close an archive filled by an earlier version or by hand, run
`chmod -R go-rwx ~/rdm-transcript-archive` once.

## Exclusion

A Claude Code project slug is the working directory with every character that
is not an ASCII letter or digit replaced by `-`. A worktree's slug therefore
starts with its main checkout's slug: `<repo>__worktrees/<item>` becomes
`<repo-slug>--worktrees-<item>`. `--exclude-project-slug` matches by prefix, so
excluding a project's slug also excludes its worktrees. An excluded project
directory is never opened.

Some sessions run outside their project's directory but review its code. So
both commands also drop a run whose recorded `args.source` slugifies to an
excluded prefix. The archive drops the whole session holding such a run; the
miner drops the run before reading its transcripts. A session without runs,
which only `--all-sessions` archives, is dropped when its main transcript shows
that it worked in a directory that slugifies to an excluded prefix.

Derive the slug from `$HOME` as above rather than spelling out a path.

## Requirements

- `RDM_ROOT` must name the plan repo that holds every mined project. The miner
  calls `--rdm-bin` with the operator's environment plus an explicit
  `--project <p>` for each run. A project the plan repo does not know turns
  into `review-unavailable` skips; the run does not abort.
- Each code-mode run's source checkout, or the main checkout of its
  `<repo>__worktrees/<item>` worktree, must still exist with the reviewed head
  in it.
- The project comes from the run's recorded `project` argument. Older runs did
  not record one (their checkout's `RDM_PROJECT` supplied it); name those with
  `--fallback-project SLUG_PREFIX=PROJECT`. The longest prefix of the session
  slug wins, then the longest prefix of the slugified source. A project cannot
  be derived from a slug, because a checkout's directory name need not match
  its rdm project.

## Reading the header

The corpus's first line is the header (`schemaVersion` 2):

- `window` gives the earliest and latest start time of the mined runs, plus
  `--until`.
- `projectSlugs` gives the include and exclude prefixes, as given.
- `counts.totals` and one `counts.groups` entry per `(project, mode)` each give:
  - `refuteRecords`, the refute records walked;
  - `items`, the records emitted;
  - `byVerdict`, `byInScope` (`true`/`false`/`unknown`) and `byDisposition`
    (`addressed`, `wont-fix`, `open`, `unpersisted`, and `none` for refuted
    findings), tallied over the items. `unpersisted` means the review holds no
    comment a reviewer could act on for the finding: none at all, or one that
    only records it as dropped, which was closed when the review was written;
  - `skips`, one count per named reason.

In every group and in the totals, `items + Σ skips == refuteRecords`. A group
with a `null` project holds records that recorded no project and matched no
fallback. A `null` mode means no mode could be recovered.

The skip reasons, in the order the miner checks them, are:

| Reason | The record … |
|---|---|
| `no-project` | recorded no project and matched no `--fallback-project` |
| `unrecoverable-mode` | has no mode in its label, run args, workflow or prompt |
| `no-transcript`, `no-prompt` | has no transcript, or no prompt turn in it |
| `unparseable-finding`, `no-verdict` | has no recoverable finding, or no verdict |
| `no-source-pin` | (code) has no base/head pin |
| `review-unavailable` | had a `rdm review list`/`show` call that failed |
| `no-review` | has no review on its target (the run never persisted) |
| `no-repository` | (code) has no source checkout or main checkout left |
| `head-unavailable` | (code) has a reviewed head that is gone from the repository |
| `no-excerpt-path`, `excerpt-unavailable`, `no-excerpt-anchor` | (code) cites no path, a path missing at the head, or no line range or quote in the file |
| `no-document-ref` | (plan) has a target that is not a plan, roadmap, task or phase ref |
| `no-review-commit` | (plan) has a review that recorded no `created_commit` |
| `document-unavailable` | (plan) has a document that `rdm <kind> show --at` cannot print |

`inScope` is `null` for verdicts written before the verdict schema had it.
`wont-fix` stays its own disposition, because it mixes deferred-but-valid
findings with rejected ones.
