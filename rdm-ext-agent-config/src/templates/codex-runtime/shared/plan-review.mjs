//! plan-review — the driver core of the standalone plan-review workflow.
//!
//! This is the **single source of truth** for the plan-review DRIVER: argument
//! parsing (`parsePlanArgs`), the pure unit/round builders, and the
//! dependency-injected orchestration (`runPlanReviewDriver`). It dispatches
//! FINDER, CONSOLIDATOR AND REFUTER AGENTS AND NOTHING ELSE — there are no
//! fetch or act agents here any more. A reviewer that needs a document runs the
//! `rdm ... show` command its prompt names (`--numbered` for the document under
//! review, `--format json` for a parent roadmap); every write the driver
//! used to make is returned as ready-to-run Bash for the orchestrator to run. Because the
//! Claude Code Workflow runtime cannot `import`/`require`, the
//! marked block below is copied BYTE-IDENTICAL into `.claude/workflows/rdm-wf-plan-review.js` by
//! `scripts/gen-workflow-review.sh`, which stamps it alongside the
//! review-refute-fix block (it is unique to the one plan-review consumer). The
//! generator's `--check`, run under `cargo nextest run` by
//! `rdm-cli/tests/workflow_review/generators.rs`, fails on drift.
//!
//! Every side effect the driver reaches is injected through `deps` (agent /
//! parallel / log / runPlanReview), so this block names NO ambient runtime global
//! and the module imports cleanly in Node — a pattern first set by the since-deleted
//! `lib/dispatch-phase.mjs`, and what makes the driver testable at all. The verify harness imports this
//! module and drives `parsePlanArgs` + `runPlanReviewDriver` against a fake
//! agent/parallel harness with ZERO LLM calls.
//!
//! The review CORE the driver consumes — `buildReviewPipeline`,
//! `classifyPlanOutcome`,
//! `gateFor`, and `summarizeFindings` — lives in `lib/review.mjs`, the canonical
//! review source. In the `.js` consumer those names arrive via the stamped review
//! block (positioned BEFORE this block). In Node they arrive via the import below,
//! which lives OUTSIDE the markers and is re-exported for the harness.

import {
  buildReviewPipeline,
  classifyPlanOutcome,
  planEscalationReason,
  gateFor,
  summarizeFindings,
  resolveReviewers,
  buildReviewCoverage,
  coverageSummaryClause,
  persistReviewCommands,
  parseCommentHeader,
  DROPPED_DISPOSITIONS,
  findingDisposition,
  rawFindingCount,
  ruleKey,
  shellQuote,
  isFullHexSha,
  reviewSourceCommand,
} from './review.mjs';

// >>> plan-review-driver:begin <<<
// Pure + dependency-injected driver logic for the standalone plan-review
// workflow.
//
// This block is the single source of truth in
// .claude/workflows/lib/plan-review.mjs and is copied BYTE-IDENTICAL into
// .claude/workflows/rdm-wf-plan-review.js (the Workflow runtime cannot load modules at
// run time) by scripts/gen-workflow-review.sh, whose --check fails on drift.
// No Date.now / Math.random — pure array/string ops plus injected async deps.
//
// `buildReviewPipeline`,
// `classifyPlanOutcome`, `gateFor`, `summarizeFindings`, `shellQuote` and
// `resolveReviewers` are NOT declared here: they belong to the canonical
// review source (lib/review.mjs) and reach this block from the stamped review
// block that precedes it in the workflow consumer (and from the import above in
// Node).

// `hoistedModelsComplete` / `computeMissingModels` are GONE with the
// `model:mechanical` bootstrap agent they guarded. There is no mechanical model
// left to resolve: the ORCHESTRATOR resolves `review-find`/`review-verify`/
// `review-consolidate` in Bash and passes the ids, and an absent id is inert (the agents inherit the
// session model).

// --- Environment args: `rdmBin` and `project` -------------------------------
//
// The CANONICAL contract every engine in this lane implements, adopted verbatim
// rather than re-invented — only the error-message prefix differs from
// lib/estimate.mjs's copy.
//
// `persistRdmBin` / `persistProjectFlag` in the stamped review block ABOVE this
// one are the same contract under distinct names (that block is stamped
// verbatim into files that already declare these). These three are this block's
// own, and the two sets never collide.

// resolveRdmBin(value) — resolve the rdm executable to invoke. An ABSENT value
// DEFAULTS to a plain `rdm` on PATH, because a plugin-installed consumer has no
// repo-local build path to pass. A present-but-wrong-TYPE value throws rather
// than silently degrading to PATH. No existence preflight — a plain fallback
// only.
function resolveRdmBin(value) {
  if (typeof value === 'string' && value.trim() !== '') return value
  if (value === undefined || value === null || typeof value === 'string') return 'rdm'
  throw new Error(
    'plan-review: rdmBin must be a string path to the rdm executable (omit it to default to `rdm` on PATH)'
  )
}

// parseProjectArg(value) — validate the OPTIONAL project name. Any falsy value
// means "emit no project flag at all", so rdm's own resolution chain applies
// downstream. The value is interpolated into agent prompts and into returned
// Bash, so whitespace and shell metacharacters are rejected rather than escaped.
function parseProjectArg(value) {
  if (!value) return ''
  if (typeof value !== 'string' || !/^[A-Za-z0-9._-]+$/.test(value)) {
    throw new Error(
      'plan-review: project must be a plain project name matching /^[A-Za-z0-9._-]+$/ (got "' + String(value) + '")'
    )
  }
  return value
}

// projectFlag(cfg) — the ` --project <name>` suffix for a PROJECT-SCOPED
// command, or '' when no project was configured. `rdm commit` is NOT
// project-scoped and deliberately carries none.
function projectFlag(cfg) {
  return cfg && cfg.project ? ' --project ' + cfg.project : ''
}

// planSourceCommand(item, pin, rdmBin, projFlag) — the pinned `rdm review
// source` command named in a plan-mode finder/refuter prompt (see
// `reviewTargetBlock`'s `mode === 'plan'` branch in the review core). Built
// through the SAME `reviewSourceCommand` helper the code-review engine's own
// `sourceCommand` const (`rdm-wf-review-refute-fix.js`'s driver region) and
// `persistReviewCommands`' persist ladder call (arch-1: the three used to
// build this string independently, and the copies had already diverged) — so
// flag order and quoting can never drift apart again. `--no-code` is ALWAYS
// passed, unconditionally — plan review runs before implementation, so an
// empty committed diff between `base` and `head` is the expected, legitimate
// case here, never a caller mistake the way it is in code mode. `rdmBin` and
// `projFlag` are taken ALREADY RESOLVED (as `resolveRdmBin`/`projectFlag`
// return them), matching the calling convention `buildReviewUnits` already
// uses for its own `RDM`/`PROJ` locals.
function planSourceCommand(item, pin, rdmBin, projFlag) {
  return reviewSourceCommand(item, pin, rdmBin, projFlag, { noCode: true }) + ' --format json'
}

// planGuidance(parsed, on) — the project guidance a plan review's agents read
// (`context.guidance`, see guidanceCommand in the review core): the plan-stage
// documents that apply to the source paths the document under review cites. `on`
// is that document's own ref, or null for a free-form plan file, which no
// operation reads: its documents are filtered by stage and reviewer alone. With a
// pin they are read in the pinned checkout at its base, otherwise at the head of
// the project's default branch.
function planGuidance(parsed, on) {
  const pin = parsed.sourcePin
  return {
    rdm: resolveRdmBin(parsed.rdmBin),
    project: projectFlag(parsed),
    stage: 'plan',
    ...(on ? { on: on } : {}),
    ...(pin ? { path: pin.path, at: pin.base } : {}),
  }
}

// parsePlanArgs(rawArgs) — resolve the four target types from a raw $ARGUMENTS
// flag string, a JSON payload, or a structured object. Returns
// { kind, roadmap, phase, task, planSlug, ... } where kind is one of
// 'task' | 'phase' | 'roadmap' | 'implementation-plan'.
//
// EVERY VALUE HERE IS AN IDENTIFIER OR A SHORT LIST. `planSlug` names the
// `plan/<slug>` document under review; `planFile` names a FREE-FORM plan by
// absolute path; `phases` names which phase stems a roadmap sweep covers.
// No document body is an argument any more — `planText` is gone with the
// transport negotiation it belonged to, because a judgment agent fetches the
// plan itself from the command its prompt names.
//
// Throws an actionable error when no target can be resolved, when an
// implementation-plan target names NO document at all, when `planSlug` /
// `planFile` are given on a non-implementation-plan target or together, or when
// an explicit `persist.on` disagrees with `plan/<planSlug>`. Those are
// argument-SHAPE throws: each reads only the arguments it was handed.
function parsePlanArgs(rawArgs) {
  let a = rawArgs || {}
  if (typeof a === 'string') {
    const trimmed = a.trim()
    if (trimmed.slice(0, 1) === '{') {
      try {
        a = JSON.parse(trimmed) || {}
      } catch (e) {
        a = { target: a }
      }
    } else {
      a = { target: a }
    }
  }
  if (!a || typeof a !== 'object') a = {}

  // Tokenize a raw $ARGUMENTS-style flag string if one was supplied.
  const rawTarget =
    typeof a.target === 'string'
      ? a.target
      : typeof a.arguments === 'string'
      ? a.arguments
      : typeof a.args === 'string'
      ? a.args
      : ''
  const tokens = rawTarget.trim() ? rawTarget.trim().split(/\s+/) : []

  let roadmap = ''
  let phase = ''
  let task = ''
  let implementationPlan = false
  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i]
    if (t === '--task') {
      task = tokens[i + 1] || ''
      i++
    } else if (t === '--roadmap') {
      roadmap = tokens[i + 1] || ''
      i++
    } else if (t === '--implementation-plan') {
      implementationPlan = true
    } else if (t.slice(0, 2) !== '--') {
      // Positional `<slug> [phase]`.
      if (!roadmap) roadmap = t
      else if (!phase) phase = t
    }
  }

  // Structured object keys supplement / override the flag string.
  if (typeof a.task === 'string' && a.task) task = a.task
  if (typeof a.roadmap === 'string' && a.roadmap) roadmap = a.roadmap
  if (typeof a.phase === 'string' && a.phase) phase = a.phase
  if (a.implementationPlan) implementationPlan = true

  // THE TWO WAYS TO NAME AN IMPLEMENTATION PLAN, both IDENTIFIERS, never a body.
  //
  // `planSlug` names a persisted `plan/<slug>` rdm document. `planFile` names a
  // FREE-FORM plan — a loose file on disk with no rdm document behind it, which
  // is the case `--implementation-plan` was originally built for and which
  // `scripts/lib/codex-runtime.mjs` is the live consumer of. A path is an
  // identifier exactly like a slug is: the reviewer runs the `cat` its prompt
  // names and reads the plan in its own context. That is the phase's rule, not
  // an exception to it — what the rule bans is a DOCUMENT crossing the argument
  // boundary, and `planText` did exactly that, which is why it is gone.
  //
  // Both are read from a STRUCTURED OBJECT KEY ONLY, deliberately never parsed
  // out of the `$ARGUMENTS` flag string, exactly like `persist` below: a
  // positional target slug must never be able to turn a plan-repo write on, nor
  // name a file to read.
  const planSlug = typeof a.planSlug === 'string' && a.planSlug.trim() !== '' ? a.planSlug.trim() : ''
  const planFile = typeof a.planFile === 'string' && a.planFile.trim() !== '' ? a.planFile.trim() : ''

  // Precedence is fixed and total: implementation-plan wins over everything
  // (it is report-only and has no persisted item), then an explicit task, then
  // a roadmap+phase pair (a single phase), then a bare roadmap (the whole
  // roadmap). A positional `<slug>` with no phase therefore behaves exactly
  // like `--roadmap <slug>`.
  let kind
  if (implementationPlan) kind = 'implementation-plan'
  else if (task) kind = 'task'
  else if (roadmap && phase) kind = 'phase'
  else if (roadmap) kind = 'roadmap'
  else
    throw new Error(
      'plan-review: no target — pass --task <slug>, --roadmap <slug>, <slug> [phase], or --implementation-plan'
    )

  // --- Source pin: the SAME flat arg names the code-review engine takes ------
  // (`source`, `base`, `expectedHead`, `expectedBranch` — see
  // rdm-wf-review-refute-fix.js's driver region), reused rather than a nested
  // shape invented for this engine. Read from STRUCTURED OBJECT KEYS ONLY, like
  // `planSlug`/`planFile`/`reviewers` above: a positional target slug
  // must never be able to pin a checkout. NONE-OR-ALL: pinning only some of the
  // four would silently review against an unverified path, so a partial pin
  // throws here, at parse time, before any agent runs — the same stance
  // the other parse-time validators on this function take.
  const rawSource = typeof a.source === 'string' ? a.source.trim() : ''
  const rawBase = typeof a.base === 'string' ? a.base.trim() : ''
  const rawExpectedHead = typeof a.expectedHead === 'string' ? a.expectedHead.trim() : ''
  const rawExpectedBranch = typeof a.expectedBranch === 'string' ? a.expectedBranch.trim() : ''
  const sourceFields = { source: rawSource, base: rawBase, expectedHead: rawExpectedHead, expectedBranch: rawExpectedBranch }
  const sourceKeyNames = Object.keys(sourceFields)
  const sourceKeysGiven = sourceKeyNames.filter((k) => sourceFields[k] !== '')
  let sourcePin = null
  if (sourceKeysGiven.length > 0) {
    const missing = sourceKeyNames.filter((k) => sourceKeysGiven.indexOf(k) === -1)
    if (missing.length > 0) {
      throw new Error(
        'plan-review: a source pin needs all four of source/base/expectedHead/expectedBranch — missing ' +
          missing.join(', ')
      )
    }
    // The same full-hex-SHA shape code review's `requireSha` enforces — on
    // BOTH `base` and `expectedHead` (correctness-1: this used to check only
    // `expectedHead`, so a malformed `base` reached `rdm review source` and
    // its failure was reported to the reviewer as checkout drift rather than
    // a bad caller argument).
    if (!isFullHexSha(rawBase)) {
      throw new Error('plan-review: base must be a full hex commit id (got "' + rawBase + '")')
    }
    if (!isFullHexSha(rawExpectedHead)) {
      throw new Error('plan-review: expectedHead must be a full hex commit id (got "' + rawExpectedHead + '")')
    }
    sourcePin = { path: rawSource, base: rawBase, head: rawExpectedHead, branch: rawExpectedBranch }
  }
  // The `--on <item>` value a pinned `rdm review source` call binds to, derived
  // from the SAME identifiers code review derives it from — `task`, or
  // `roadmap`+`phase` — never a new hoisted key. `null` when neither resolves
  // (a bare roadmap sweep with no single phase, or a task-less implementation
  // plan) — the `buildReviewUnits` path derives each unit's own `--on` from its
  // own `target` instead of reading this field; only the `implementation-plan`
  // branch (which has no unit list) actually consumes it.
  const sourceItem = task ? 'task/' + task : roadmap && phase ? 'phase/' + roadmap + '/' + phase : null
  if (sourcePin && kind === 'implementation-plan' && !sourceItem) {
    throw new Error(
      'plan-review: source is pinned but no item to bind it to — pass task "<slug>" or roadmap "<slug>" + phase ' +
        '"<stem>" alongside implementationPlan'
    )
  }

  // --- Caller-supplied values. Read from STRUCTURED OBJECT KEYS ONLY, never
  // parsed out of the `$ARGUMENTS` flag string, which would let a raw prose
  // target string masquerade as one of them.
  //
  // `fetched` is GONE. It was the hoist that let a caller supply the document
  // body the fetch agent would otherwise transcribe. There is no fetch agent and
  // no transcription: a reviewer reads the document itself. What a caller passes
  // now is what it knows and the engine cannot — which PHASES to sweep and
  // which reviews the item has already had.
  const wontFixedTexts = Array.isArray(a.wontFixedTexts) ? a.wontFixedTexts : null
  // The CALLER-SUPPLIED REVIEWER OVERRIDE, applied to every review unit in this
  // run. Read from a STRUCTURED key only, exactly like `fetched` below — a
  // positional target slug must never be able to change which reviewers run.
  // Absent (null) means each unit runs the set for its own document kind; see
  // the review core's `resolveReviewers`. An unrecognised name is dropped
  // silently there and shows in coverage.
  //
  // ONE list for the whole run, deliberately, and EXACT rather than narrowed to
  // a unit's rubric. A roadmap sweep applies it to the roadmap-body unit and to
  // every phase unit alike: a caller that names `scope` to grade the phases
  // accepts it running against the body too, and that choice is visible in each
  // unit's `coverage.selected`. A second per-kind key would be a second
  // mechanism for the caller to keep in sync.
  const reviewers = Array.isArray(a.reviewers) ? a.reviewers.filter((r) => typeof r === 'string') : null
  // WHETHER THE PARENT ROADMAP RECORDS AN INTENT, stated by the caller — the
  // engine reads no document, so it cannot see the `## Intent` section itself.
  // Only the literal `true` counts; anything else (absent, a string, a number)
  // is false. It adds the `intent-alignment` reviewer to a phase unit's default
  // set and has no effect on any other unit or on an explicit `reviewers` list.
  // Read from a STRUCTURED key only, like `reviewers`.
  const intentRecorded = a.intentRecorded === true
  // RESOLVED HERE, at parse time: the ONE refusal the reviewer-selection design keeps — a set that
  // resolves to NO reviewer at all — has to escape the DRIVER, and inside
  // `reviewUnit` it cannot. `reviewUnit` runs inside a `_parallel` thunk, and
  // `parallel()`'s documented thrown-thunk → null degradation turns that throw
  // into a dropped unit: a mistyped reviewer name reviewed nothing and reported
  // `0 unit(s) reviewed`, indistinguishable from a clean sweep. Resolving before
  // any thunk exists puts the refusal back where it was designed to be — the
  // result is discarded, since each unit resolves its own set from the same
  // list, and every OTHER part of the contract (an unrecognised name dropped
  // silently, no floor on the set's size) is untouched by calling it early.
  // Deliberately the TWO-argument form: it only refuses a list that names no
  // reviewer, which does not depend on the target kind (an omitted list always
  // resolves to a non-empty set).
  resolveReviewers('plan', reviewers)
  // The PHASE STEMS a roadmap sweep covers. The engine does NOT read a roadmap
  // to discover them: the orchestrator ran `rdm roadmap show` itself and says
  // which phases to review. Each entry is `{ stem, status?, priorReviews? }`
  // — `stem` is required, the rest are what the caller happens to know. With no
  // list, a roadmap target reviews the roadmap document ALONE.
  const phases = Array.isArray(a.phases)
    ? a.phases
        .map((p) => (typeof p === 'string' ? { stem: p } : p))
        .filter((p) => p && typeof p === 'object' && typeof p.stem === 'string' && p.stem.trim() !== '')
    : null
  // The reviews already recorded on this target, as `rdm review list --on
  // <ref> --format json` reports them. Feeds the round channel (see
  // priorRoundFromReviews / priorFindingsFromReviews / priorRules). Absent fails
  // toward round 0.
  const priorReviews = Array.isArray(a.priorReviews) ? a.priorReviews : null
  // The project's plan-stage rules, `[{ path, kind, trust_model }]`, as `rdm guidance list
  // --stage plan --format json` reports them at the revision the reviewers read the
  // documents at. They decide which broken rule can escalate (see ruleKind in the review
  // core) and whether a finding that depends on an attacker counts (see trustModelState
  // there). Absent, no rule has a kind and every confirmed violation is a rework. That is
  // `null` and not `[]`, which says that the project has no guidance document.
  const rules = Array.isArray(a.rules) ? a.rules : null
  // The resolved `review-find` / `review-verify` / `review-consolidate` model
  // ids for the judgment sites, threaded into the finder/refuter/consolidator
  // agent() calls inside
  // buildReviewPipeline. The ORCHESTRATOR resolves them in Bash; an absent id is
  // inert and the agent inherits the session model.
  const findModel = typeof a.findModel === 'string' && a.findModel.trim() !== '' ? a.findModel.trim() : null
  const verifyModel = typeof a.verifyModel === 'string' && a.verifyModel.trim() !== '' ? a.verifyModel.trim() : null
  const consolidateModel =
    typeof a.consolidateModel === 'string' && a.consolidateModel.trim() !== '' ? a.consolidateModel.trim() : null
  // The matching reasoning efforts — the `effort` half of the same resolved
  // `--format json` profiles. Normalised exactly like the model ids; the VALUE
  // is validated by the review core (buildReviewPipeline) before any agent is
  // dispatched, and an absent effort adds no `effort` key to any agent() call.
  const findEffort = typeof a.findEffort === 'string' && a.findEffort.trim() !== '' ? a.findEffort.trim() : null
  const verifyEffort = typeof a.verifyEffort === 'string' && a.verifyEffort.trim() !== '' ? a.verifyEffort.trim() : null
  const consolidateEffort =
    typeof a.consolidateEffort === 'string' && a.consolidateEffort.trim() !== '' ? a.consolidateEffort.trim() : null
  // The two ENVIRONMENT axes: which rdm executable every command this engine
  // builds or names in a prompt invokes, and which project the project-scoped
  // ones are scoped to. Read from STRUCTURED OBJECT KEYS ONLY, never parsed out
  // of the `$ARGUMENTS` flag string — the same rule `persist`, `reviewers` and
  // `planFile` follow, and it matters most here: a positional target slug must
  // never be able to choose which binary runs. RESOLVED HERE, at parse time,
  // like `reviewers` above, so an invalid value throws before any agent
  // burns a token. An absent `rdmBin` yields a plain `rdm` on PATH; an absent
  // `project` yields '' and therefore no flag at all, never a default.
  const rdmBin = resolveRdmBin(a.rdmBin)
  const project = parseProjectArg(a.project)
  // The PERSIST switch — record this review as a REAL rdm review:
  // https://github.com/edpaget/rdm/blob/main/docs/specs/lane/recorded-reviews.md
  // Read from a STRUCTURED
  // key only: a positional target slug must never be able to turn writing into
  // the plan repo on. Default ON for a target with an rdm item behind it (a
  // roadmap, phase or task, or a plan named by `planSlug`), and `persist: false`
  // opts out; a plan with no slug has nothing to record a review on and
  // defaults OFF. It no longer WRITES anything — it makes the engine return the
  // ladder that would.
  let persist = resolvePersistArg(a.persist, { kind: kind, planSlug: planSlug })
  // `planSlug` names a REAL persisted rdm document, so every way of using it
  // wrongly is caught HERE, at parse time, before any agent() call. Each throw names both halves of the
  // disagreement so the caller can see which one to change.
  if (planSlug && kind !== 'implementation-plan') {
    throw new Error(
      'plan-review: planSlug ' +
        planSlug +
        ' requires --implementation-plan, but the target resolved to kind ' +
        kind +
        ' — a slug on a roadmap/phase/task target would be silently ignored'
    )
  }
  if (planFile && kind !== 'implementation-plan') {
    throw new Error(
      'plan-review: planFile ' +
        planFile +
        ' requires --implementation-plan, but the target resolved to kind ' +
        kind +
        ' — a file on a roadmap/phase/task target would be silently ignored'
    )
  }
  if (planSlug && planFile) {
    throw new Error(
      'plan-review: planSlug ' +
        planSlug +
        ' and planFile ' +
        planFile +
        ' both name the plan under review — pass exactly one, so the graded document is never in doubt'
    )
  }
  // A REVIEW THAT CAN GRADE NOTHING NEVER RUNS. An implementation-plan target
  // naming neither a slug nor a file has no document any reviewer can reach, and
  // before this throw existed such a run dispatched every reviewer against the
  // literal string "(the implementation plan provided in context)" with nothing
  // in context, then returned `outcome: reviewed`, `coverage.complete: true` — a
  // clean, complete-looking approval of an empty document. Coverage cannot see
  // this (every reviewer DID run), so the refusal belongs here, at parse time,
  // before any agent burns a token. It is the no-target throw above applied to
  // the one target kind that could resolve without naming anything.
  if (kind === 'implementation-plan' && !planSlug && !planFile) {
    throw new Error(
      'plan-review: --implementation-plan names no document — pass planSlug ' +
        '"<slug>" for a persisted plan/<slug>, or planFile "/abs/path/to/plan.md" for a free-form one. ' +
        'Reviewing with neither would grade an empty document and report it clean.'
    )
  }
  if (planSlug) {
    // The dual-supply throw `planText` used to need is above, now between the
    // two IDENTIFIERS rather than between an identifier and a body: whichever
    // one is given, the reviewer reads the document itself, so there is no
    // transcription to disagree with — only which document to read.
    if (persist && typeof persist.on === 'string' && persist.on !== 'plan/' + planSlug) {
      throw new Error(
        'plan-review: persist.on ' + persist.on + ' disagrees with planSlug ' + planSlug + " (expected 'plan/" + planSlug + "')"
      )
    }
  }
  // A free-form `--implementation-plan` (a `planFile`, no `planSlug`) genuinely
  // has nothing to hang a review off — a loose file is not an rdm document and
  // no `review --on` ref names it — so persist is forced off. `planSlug` is what
  // tells the two apart: a plan named by slug IS a first-class persisted rdm
  // document (`plan/<slug>`), and its verdict is recorded there like any other
  // target's. Surfaced as a flag so the driver can log it rather than silently
  // dropping a caller's request.
  const persistIgnored = !!(persist && kind === 'implementation-plan' && !planSlug)
  if (persistIgnored) persist = null

  return {
    kind: kind,
    roadmap: roadmap,
    phase: phase,
    task: task,
    planSlug: planSlug,
    planFile: planFile,
    sourcePin: sourcePin,
    sourceItem: sourceItem,
    phases: phases,
    priorReviews: priorReviews,
    wontFixedTexts: wontFixedTexts,
    reviewers: reviewers,
    intentRecorded: intentRecorded,
    findModel: findModel,
    verifyModel: verifyModel,
    findEffort: findEffort,
    verifyEffort: verifyEffort,
    consolidateModel: consolidateModel,
    consolidateEffort: consolidateEffort,
    rules: rules,
    rdmBin: rdmBin,
    project: project,
    persist: persist,
    persistIgnored: persistIgnored,
  }
}

// resolvePersistArg(value, target) — the legal shapes of the `persist` arg, and
// a THROW on anything else. `target` is `{ kind, planSlug }`; it has an rdm item
// behind it when `kind` is roadmap, phase or task, or when it is an
// implementation plan named by a non-empty `planSlug`. An omitted `target`
// counts as having none.
//
//   absent / null, item behind   -> { on: null }    (on, the default)
//   absent / null, no item       -> null            (off; nothing to record on)
//   false                        -> null            (off, the explicit opt-out)
//   true / {}                    -> { on: null }    (on; derive the ref per unit)
//   { on: '<rdm review ref>' }   -> { on: '<ref>' } (on; explicit single target)
//
// Throwing on an unrecognized shape is deliberate: a silent "off" would turn a
// typo into a review that was never recorded, with nothing in the transcript to
// say so.
function resolvePersistArg(value, target) {
  if (value === false) return null
  if (value === undefined || value === null) {
    const t = target || {}
    const hasItem =
      t.kind === 'roadmap' ||
      t.kind === 'phase' ||
      t.kind === 'task' ||
      (t.kind === 'implementation-plan' && typeof t.planSlug === 'string' && t.planSlug !== '')
    return hasItem ? { on: null } : null
  }
  if (value === true) return { on: null }
  if (typeof value === 'object' && !Array.isArray(value)) {
    const on = value.on
    if (on === undefined || on === null) return { on: null }
    if (typeof on === 'string' && on.trim() !== '') return { on: on.trim() }
  }
  throw new Error(
    'plan-review: persist must be omitted, `true`, `{}`, or `{ on: "<rdm review ref>" }` — got ' + JSON.stringify(value)
  )
}

// persistTargetFor(unit, persist, unitCount) — the `rdm review --on` ref for ONE
// review unit. Pure.
//
// An explicit `persist.on` is honored ONLY on a single-unit run. A roadmap
// fan-out reviews N units independently, so collapsing them onto one caller-
// supplied target would merge N independent reviews into one — the ref is
// derived per unit instead.
//
// This is the ONE place a plan-review persist ref is built. The writer treats
// `target` as opaque and never prefixes anything (see review.mjs's
// persistReviewCommands), so a mistake here cannot be repaired downstream.
function persistTargetFor(unit, persist, unitCount) {
  const u = unit || {}
  const count = typeof unitCount === 'number' ? unitCount : 1
  if (persist && typeof persist.on === 'string' && persist.on !== '' && count === 1) return persist.on
  if (u.kind === 'phase') return 'phase/' + u.roadmap + '/' + u.ident
  if (u.kind === 'task') return 'task/' + u.ident
  return 'roadmap/' + u.ident
}

// `buildActPrompt` is gone with the `act:*` agent. Applying a small plan fix and
// filing a large finding as a task are judgment PLUS a write, which is exactly
// what the orchestrator is: it reads the returned findings and acts. The
// rule for each disposition still travels — it is the Act step of the review core's
// spec, rendered into every review skill.

// --- Round-capping helpers (bounds repeated plan-review passes on one item) --
// A ROUND AUDIT NOTE is rendered for a non-`reviewed` unit after each pass,
// following the shipped `## Estimate <difficulty> — <justification>` body-note
// convention: a `## Plan Review Round <N> — <outcome>` header followed by one
// bullet per surviving finding. `formatRoundNote` below only RENDERS it — the
// engine returns it to the caller as `roundNote` for a human-readable log. It never
// feeds the round channel; the driver's own round state comes solely
// from `unit.priorReviews`, described below.
//
// IMPORTANT: repeat-filtering below is REPORTING-ONLY. It thins what gets
// written to the audit note / shown to a human so an unresolved complaint
// is not re-litigated verbatim every round — it must NEVER be used to decide
// the round's outcome. Rounds 1 and 2 both classify from the FULL (wont-fix-
// suppressed, repeat-UNfiltered) survivor set, so a finding that is still
// genuinely present and confirmed keeps the plan in rework/escalated on round
// 2 exactly as it would on round 1 — it cannot silently "age out" into a pass
// purely by being repeated. Only an actual fix (the finder stops reporting
// it) or an explicit human `wont-fix` removes a finding from the outcome.

// --- The review-derived round channel ----------------------------------------
// The ONLY input to the round cap: `unit.priorReviews`, shaped into
// `{ round, findings }` by `priorRoundFromReviews`/`priorFindingsFromReviews`
// below. This channel is read UNCONDITIONALLY by `reviewUnit` — regardless of
// whether THIS pass sets `persist` — so `round = prior.round + 1`,
// `classifyRoundOutcome(round, survivors, priorRules(…), coverage)`, and `partitionRepeats(survivors,
// prior.findings)` engage as soon as at least one PRIOR pass persisted a
// review for the target. No prior persisted review ⇒ `priorReviews` is a
// caller-supplied EMPTY ARRAY ⇒ round 1, the same "fails toward round 0"
// stance `priorRoundFromReviews` documents below — there is no second,
// body-note-derived channel.
//
// An empty array is not the only way `unit.priorReviews` can be missing,
// though, and the two are NOT the same claim: `[]` says "the caller ran `rdm
// review list` and there were none" (genuinely round 1); a bare absence
// (`null` — the caller never supplied the key, e.g. skipped `rdm review
// list` entirely) says "the caller does not know" and must not be reported as
// the same thing. `reviewUnit` tells them apart via `roundUnknown`
// (`!Array.isArray(unit.priorReviews)`) and reports it visibly — see
// `roundUnknownClause` below. The round STILL reports 1 either way (no
// arithmetic changes), but only the genuinely-empty case reports it silently.

// `extractPriorReviewsFromTranscript` is gone with the transcript it read. The
// prior reviews now arrive as CALLER DATA (`priorReviews` per unit): the
// orchestrator runs `rdm review list --on <target> --format json` in Bash and
// passes the parsed array. The two functions below read that array exactly as
// they read the extracted one, so the round channel is unchanged.

// priorRoundFromReviews(reviews) — how many rounds this target has already
// been through: every non-draft review recorded against it. A null/unparseable
// list fails TOWARD 0 (the cap engages later, never never). This function
// itself stays silent about WHY it returned 0 — a genuinely empty `[]` and a
// missing/non-array `reviews` both land here — because the caller
// (`reviewUnit`) is the one that computes `roundUnknown` separately and
// surfaces the absent case; this helper's job is only the count.
//
// A HUMAN's review on the same target counts. That is deliberate: a round is a
// pass over the plan, whoever made it, and filtering by author would let an
// agent loop forever alongside a human who keeps requesting changes.
function priorRoundFromReviews(reviews) {
  if (!Array.isArray(reviews)) return 0
  return reviews.filter((r) => r && r.state !== 'draft').length
}

// latestPriorReview(reviews) — the most recently created non-draft review, by
// `created` then `id` (both are timestamp-ordered), never by array position.
function latestPriorReview(reviews) {
  if (!Array.isArray(reviews)) return null
  const considered = reviews.filter((r) => r && r.state !== 'draft')
  if (considered.length === 0) return null
  let best = considered[0]
  for (let i = 1; i < considered.length; i++) {
    const key = (r) => String((r && (r.created || r.id)) || '')
    if (key(considered[i]) > key(best)) best = considered[i]
  }
  return best
}

// priorFindingsFromReviews(reviews) — the LATEST prior review's comments, mapped
// back into the `{ kind, concern, what_fails }` shape `partitionRepeats`
// consumes, through the writer's own inverse parser (`parseCommentHeader`) so
// the two cannot drift. A comment whose body does not carry the header — a
// human-written one — is SKIPPED, never crashed on and never signature-matched
// as a repeat. So is a finding that round dropped, and a refuter's correction:
// neither was reported as a finding then, so one that survives now is new.
function priorFindingsFromReviews(reviews) {
  const latest = latestPriorReview(reviews)
  if (!latest) return []
  const comments = Array.isArray(latest.comments) ? latest.comments : []
  const out = []
  for (let i = 0; i < comments.length; i++) {
    const c = comments[i]
    const h = parseCommentHeader(c && c.body)
    if (!h || h.disposition === 'correction' || DROPPED_DISPOSITIONS.indexOf(h.disposition) !== -1) continue
    out.push({ kind: h.kind, concern: h.dimension, what_fails: h.whatFails })
  }
  return out
}

// isCompletedRound(review) — is this a finished review of this engine? Every one of
// them states what its finders produced (`recordSummary` in the review core), a clean
// review included, which has no comment to be recognized by. A person's review does not,
// nor does one that failed before it had a result, and in one that no reviewer could
// start nobody looked: none of these says anything about which rules still hold.
function isCompletedRound(review) {
  return !!review && review.state !== 'draft' && /^Finder outputs: \d+ \([1-9]\d* of /m.test(String(review.body || ''))
}

// priorRules(reviews) → `{ confirmed, disputed }`, the rules (as `ruleKey`s) that earlier
// reviews of this document say something about, for `classifyPlanOutcome`:
//   * `confirmed` — the rules whose violation the latest completed round confirmed;
//   * `disputed` — the rules of the comments of any review that were resolved
//     `wont-fix` with a reply. A comment the persist script closed has no reply and
//     disputes nothing.
// Both are empty on a first round, and for reviews written before a finding had a kind,
// whose comments carry no rule.
function priorRules(reviews) {
  const considered = (Array.isArray(reviews) ? reviews : []).filter((r) => r && r.state !== 'draft')
  const rulesOf = (review, holds) =>
    (review && Array.isArray(review.comments) ? review.comments : [])
      .map((comment) => ({ comment: comment || {}, header: parseCommentHeader(comment && comment.body) }))
      .filter((c) => c.header && c.header.rule && holds(c.comment, c.header))
      .map((c) => ruleKey(c.header.rule))
  return {
    confirmed: rulesOf(latestPriorReview(considered.filter(isCompletedRound)), (comment, header) => header.disposition === 'confirmed'),
    disputed: considered.flatMap((review) =>
      rulesOf(review, (comment) => comment.status === 'wont-fix' && typeof comment.reply === 'string' && comment.reply.trim() !== '')
    ),
  }
}

// roundUnknownClause(reportedUnit) — the marker that makes a unit whose round
// could not be determined self-describing in its summary line: a
// caller-absent input (`priorReviews`) is reported visibly rather than
// silently taking the same fallback value a genuinely-empty input would.
// Empty whenever `roundUnknown` is not `true` (including a healthy
// `priorReviews: []` — a caller that looked and found no prior reviews really
// is on round 1), so a run that supplied its prior reviews renders
// byte-unchanged. Present regardless of outcome: a round that could not be
// determined is worth flagging on every outcome, since `round` (still
// reported as 1, per the "fails toward round 0" stance) feeds the round-cap
// arithmetic for every later pass too.
function roundUnknownClause(reportedUnit) {
  const u = reportedUnit || {}
  if (u.roundUnknown !== true) return ''
  return (
    ' [round unknown: no priorReviews were supplied for this target, so round ' +
    (typeof u.round === 'number' ? u.round : 1) +
    ' could not be verified against the target\'s actual review history — pass `rdm review list --on <target> ' +
    '--format json` as priorReviews, or treat this pass as round 1 deliberately]'
  )
}

// formatRoundNote(round, outcome, findings) — pure: render the audit-note
// block text (no surrounding blank lines — the caller joins with '\n\n').
function formatRoundNote(round, outcome, findings) {
  const list = Array.isArray(findings) ? findings : []
  const lines = ['## Plan Review Round ' + round + ' — ' + outcome]
  if (list.length === 0) {
    lines.push('- (no surviving findings)')
  } else {
    for (let i = 0; i < list.length; i++) {
      const f = list[i] || {}
      lines.push('- [' + (f.kind || 'finding') + '] ' + (f.concern || 'general') + ': ' + (f.what_fails || f.id || ''))
    }
  }
  return lines.join('\n')
}

// normalizeWords(text) — lowercase, strip punctuation, split into significant
// (length > 3) words. A deterministic string op, not a real fuzzy-matching
// library — used only by the two heuristics below.
function normalizeWords(text) {
  const s = String(text || '')
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, ' ')
  return s.split(/\s+/).filter((w) => w.length > 3)
}

// findingSignature(finding) — the deterministic text used for repeat
// detection: concern plus normalized what_fails words.
function findingSignature(finding) {
  const concern = (finding && finding.concern) || ''
  const what = (finding && (finding.what_fails || finding.id)) || ''
  return concern + '::' + normalizeWords(what).join(' ')
}

// partitionRepeats(survivors, priorFindings) — REPORTING-ONLY split into
// { repeats, fresh } by exact signature match against the prior round's
// recorded findings. Never used to decide the outcome (see header note): a
// false negative here (a repeat wrongly treated as fresh) only re-lists
// something in the note, it never changes pass/fail.
function partitionRepeats(survivors, priorFindings) {
  const list = Array.isArray(survivors) ? survivors : []
  const prior = Array.isArray(priorFindings) ? priorFindings : []
  const priorSigs = prior.map(findingSignature)
  const repeats = []
  const fresh = []
  for (let i = 0; i < list.length; i++) {
    const f = list[i]
    const isRepeat = priorSigs.indexOf(findingSignature(f)) !== -1
    ;(isRepeat ? repeats : fresh).push(f)
  }
  return { repeats: repeats, fresh: fresh }
}

// wontFixOverlapMatches(finding, wontFixedTexts) — a deterministic, pure,
// conservative token-overlap heuristic. `rdm search` already did the real
// typo-tolerant fuzzy matching on the fetch side to produce the wont-fixed
// candidate list; this is a SECOND, stricter gate applied client-side. A
// finding is only suppressed when a large majority of its significant words
// appear in a candidate wont-fixed task's text AND at least
// WONTFIX_MIN_OVERLAP_WORDS of them do — biased toward under-suppressing,
// since a false suppress removes a live finding from BOTH the report and the
// outcome, while a false miss only re-reports something already dismissed.
const WONTFIX_OVERLAP_RATIO = 0.7
const WONTFIX_MIN_OVERLAP_WORDS = 3
function wontFixOverlapMatches(finding, wontFixedTexts) {
  const findingWords = normalizeWords((finding && (finding.what_fails || finding.id)) || '')
  if (findingWords.length < WONTFIX_MIN_OVERLAP_WORDS) return false
  const findingSet = new Set(findingWords)
  const list = Array.isArray(wontFixedTexts) ? wontFixedTexts : []
  for (let i = 0; i < list.length; i++) {
    const textWords = new Set(normalizeWords(list[i]))
    let overlap = 0
    findingSet.forEach((w) => {
      if (textWords.has(w)) overlap++
    })
    if (overlap >= WONTFIX_MIN_OVERLAP_WORDS && overlap / findingSet.size >= WONTFIX_OVERLAP_RATIO) return true
  }
  return false
}

// suppressWontFixed(survivors, wontFixedTexts) — drop any survivor matching an
// already-wont-fixed task. Removes it from consideration ENTIRELY: both the
// report and the outcome (a human already explicitly overruled it) — unlike
// repeat-filtering above, which is reporting-only.
function suppressWontFixed(survivors, wontFixedTexts) {
  const list = Array.isArray(survivors) ? survivors : []
  if (!Array.isArray(wontFixedTexts) || wontFixedTexts.length === 0) return list.slice()
  return list.filter((f) => !wontFixOverlapMatches(f, wontFixedTexts))
}

// recordWontFixed(survivors, record, wontFixedTexts) → `{ survivors, record }`:
// what `suppressWontFixed` keeps, and the pipeline's record with every finding it
// dropped moved from its former count to `wont-fixed` and added to `dropped`. A
// dropped finding still leaves the report and the outcome; it does not leave the
// record. A null record (an injected `runPlanReview` that returns none) stays
// null. Pure; `record` is not modified.
function recordWontFixed(survivors, record, wontFixedTexts) {
  const kept = suppressWontFixed(survivors, wontFixedTexts)
  const closed = (Array.isArray(survivors) ? survivors : []).filter((f) => kept.indexOf(f) === -1)
  if (!record) return { survivors: kept, record: null }
  if (closed.length === 0) return { survivors: kept, record: record }
  const dispositions = { ...record.dispositions, 'wont-fixed': 0 }
  for (let i = 0; i < closed.length; i++) {
    const count = rawFindingCount(closed[i])
    dispositions[findingDisposition(closed[i])] -= count
    dispositions['wont-fixed'] += count
  }
  // A correction names what became of the finding it came from.
  const isClosed = (origin) => closed.some((f) => f.id === origin.id && f.what_fails === origin.what_fails)
  return {
    survivors: kept,
    record: {
      ...record,
      dispositions: dispositions,
      dropped: record.dropped.concat(closed.map((f) => ({ ...f, disposition: 'wont-fixed' }))),
      corrections: record.corrections.map((c) =>
        isClosed(c.correctionOf) ? { ...c, correctionOf: { ...c.correctionOf, disposition: 'wont-fixed' } } : c
      ),
    },
  }
}

// classifyRoundOutcome(round, survivors, prior, coverage) — the round-outcome capper. EVERY
// round classifies from the FULL (wont-fix-suppressed but repeat-unfiltered)
// survivor set via classifyPlanOutcome, exactly as an uncapped run would. `prior` is
// `priorRules`'s answer, `coverage` the pipeline's.
//
// ONE CHANNEL, ONE CLASSIFIER. The prior `{ round, findings }` state comes
// solely from `unit.priorReviews` — the reviews already persisted on the
// target, supplied by the caller — regardless of whether THIS pass sets
// `persist`. There is no second, body-note-derived channel: `formatRoundNote`
// renders a human-readable audit note only and never
// feeds back into this function. This function, its input (the repeat-
// UNFILTERED survivor list), and the reporting-only rule on `partitionRepeats`
// are the only path, so a repeat can never age a still-present confirmed
// finding out into a pass. `unit.priorReviews` absent (not merely empty) is a
// SEPARATE signal — `roundUnknown`, computed and reported by `reviewUnit`,
// not by this function — that this pass's round number could not actually be
// verified; it still classifies here as round 1, the same as a genuinely
// empty prior set.
// Round 3+ then escalates only when that base outcome is still non-`reviewed`,
// so an item can never loop forever on an unresolved finding — while a plan
// that was genuinely fixed on the third pass still passes. The cap is an
// anti-loop valve, not a penalty for having needed three rounds: escalating a
// clean survivor list would send a human a plan with nothing left to decide.
function classifyRoundOutcome(round, survivors, prior, coverage) {
  const base = classifyPlanOutcome(survivors, prior, coverage)
  if (round >= 3 && base !== 'reviewed') return 'escalated'
  return base
}

// escalationCause(round, survivors, prior, coverage) — what an escalated unit leaves to a person:
// `planEscalationReason`'s text, and the round when it is only the cap above that
// escalated.
function escalationCause(round, survivors, prior, coverage) {
  const capped = classifyPlanOutcome(survivors, prior, coverage) === 'rework'
  return [
    capped ? 'review round ' + round + ' still found something to change, and no further round is run' : '',
    planEscalationReason(survivors, prior, coverage),
  ]
    .filter((text) => text !== '')
    .join('; ')
}

// `buildWontFixFetchPrompt`, `buildRoundNoteWritePrompt`,
// `assembleRoadmapFetchFromTranscript` and `WONTFIX_LIST_SCHEMA` are gone.
//
// The wont-fix list is one `rdm search "" --tag plan-review --status wont-fix
// --type task` the orchestrator runs; it passes the titles as `wontFixedTexts`,
// which was always the caller-suppliable path and is now the only one.
//
// The round note is no longer WRITTEN by this engine either. `formatRoundNote`
// above still renders the block — it is pure — and the driver returns it on the
// unit as `roundNote`; appending it to the item body is a read-modify-write, so
// it belongs to the orchestrator like every other write.

// TERMINAL_PHASE_STATUSES / isTerminalPhaseStatus(status) — the roadmap-wide
// sweep (buildReviewUnits' roadmap branch below) excludes a phase whose
// status is EXACTLY `done` or `wont-fix` from the review pipeline entirely:
// there is no implementation left to vet (task
// plan-review-skips-terminal-phases, "Why it matters beyond cost").
//
// FAIL-OPEN by construction: `isTerminalPhaseStatus` is an exact string match
// against a small, closed list. Anything else — a missing status, an empty
// string, a typo, a future status value this list has not caught up to —
// evaluates false, so the phase STAYS in the fan-out. A silently-narrowed
// sweep is the same failure shape as a silently-skipped review dimension; this
// filter is only ever allowed to add a skip when it is certain, never to
// infer one from absence. No caller needs to special-case a missing
// `p.status` separately — this one predicate covers it.
//
// DECISION (task plan-review-skips-terminal-phases, "Suggested direction" §3):
// this filter applies ONLY to the roadmap-wide sweep. An explicitly-targeted
// single phase (`--roadmap <slug> <phase>` / positional `<slug> <phase>`) or
// task is always reviewed regardless of status — the phase/task branch of
// buildReviewUnits below never reads a status field at all, so it is
// structurally exempt rather than exempted by a conditional here.
const TERMINAL_PHASE_STATUSES = ['done', 'wont-fix']
function isTerminalPhaseStatus(status) {
  return typeof status === 'string' && TERMINAL_PHASE_STATUSES.indexOf(status) !== -1
}

// formatSkippedPhasesClause(skippedPhases) — the human-visible terminal-phase-
// skip clause, appended to the roadmap sweep's aggregate summary and final log
// line by runPlanReviewDriver. Empty string when nothing was skipped, so a
// sweep with no terminal phases renders byte-unchanged — following the same
// discipline as coverageSummaryClause. A skip must never be
// silent: this is the one place the human-visible surfaces name it; the same
// list is also returned machine-readably as `result.skippedPhases`.
function formatSkippedPhasesClause(skippedPhases) {
  const list = Array.isArray(skippedPhases) ? skippedPhases : []
  if (list.length === 0) return ''
  return (
    ' — skipped ' +
    list.length +
    ' terminal phase(s) from the sweep: ' +
    list.map((p) => p.stem + ' (' + p.status + ')').join(', ')
  )
}

// buildReviewUnits(parsed) — pure: turn a parsed target into the list of
// independent review units. A `phase`/`task` target is a single unit; a
// `roadmap` target is the roadmap body plus one unit per CALLER-SUPPLIED,
// non-terminal phase stem, each reviewed independently. Returns
// `{ units, skippedPhases }`.
//
// IT READS NOTHING AND NEEDS NOTHING READ. Each unit carries IDENTIFIERS only:
// the ref the reviewers review (`target`), the read commands they run
// themselves — `itemCommand`, the unit's OWN document as a line-numbered
// `rdm ... show --numbered` (so a finder's `start_line`/`end_line` can only
// ever name lines of the document the review is persisted on), and
// `roadmapCommand`, an un-numbered `roadmap show --format json`, where a
// parent roadmap exists and its `## Intent` is relevant, `tagsCommand`, which
// prints the item's tags, and on the roadmap unit `phaseCommands`, one command per
// phase, with which its `specification` reviewer compares them — and the prior
// reviews the caller supplied for the round channel. There is no body here to be empty, so the old fail-closed
// "an unread plan must never be silently marked reviewed" branch has nothing
// left to guard: an unreadable document now fails inside the reviewer that
// tried to read it, and shows up as a missing dimension in `coverage`.
//
// WITH NO `phases` LIST a roadmap target reviews the roadmap document ALONE.
// The engine does not read a roadmap to discover its phases — the orchestrator
// says which to sweep, because it is the one that read the roadmap.
function buildReviewUnits(parsed) {
  // The ENVIRONMENT axes, as parsePlanArgs resolved them. Re-resolved here (not
  // read raw) so a caller driving this pure builder directly still gets the
  // documented fallbacks rather than `undefined` spliced into a command.
  const RDM = resolveRdmBin(parsed && parsed.rdmBin)
  const PROJ = projectFlag(parsed)
  const roadmapCommand = parsed.roadmap ? RDM + ' roadmap show ' + parsed.roadmap + PROJ + ' --format json' : null
  if (parsed.kind === 'roadmap') {
    const phases = Array.isArray(parsed.phases) ? parsed.phases : []
    const phaseShow = (stem) => RDM + ' phase show ' + stem + ' --roadmap ' + parsed.roadmap + PROJ
    // The roadmap unit's OWN document is the roadmap, so it is read once,
    // numbered, as `itemCommand` — and gets no `roadmapCommand`, rather than
    // the same document twice, once numbered and once not.
    const units = [
      {
        kind: 'roadmap',
        ident: parsed.roadmap,
        roadmap: parsed.roadmap,
        priorReviews: parsed.priorReviews,
        target: 'roadmap/' + parsed.roadmap,
        itemCommand: RDM + ' roadmap show ' + parsed.roadmap + PROJ + ' --numbered',
        roadmapCommand: null,
        tagsCommand: RDM + ' roadmap show ' + parsed.roadmap + PROJ + ' --no-body',
        // EVERY phase, the terminal ones that get no unit included: an open phase
        // can contradict what a `done` one delivered, or rely on what a `wont-fix`
        // one never will. Printed plain: a line span may only name lines of the
        // roadmap document, and `--numbered` leaves out the status.
        phaseCommands: phases.length > 1 ? phases.map((p) => phaseShow(p.stem)) : null,
        guidance: planGuidance(parsed, 'roadmap/' + parsed.roadmap),
      },
    ]
    const skippedPhases = []
    for (let i = 0; i < phases.length; i++) {
      const p = phases[i]
      // FAIL-OPEN: only an exact `done`/`wont-fix` skips. A missing or unknown
      // status keeps the phase in the sweep — a silently narrowed sweep is the
      // same failure shape as a silently skipped reviewer.
      if (isTerminalPhaseStatus(p.status)) {
        skippedPhases.push({ stem: p.stem, status: p.status })
        continue
      }
      const phaseTarget = 'phase/' + parsed.roadmap + '/' + p.stem
      units.push({
        kind: 'phase',
        ident: p.stem,
        roadmap: parsed.roadmap,
        priorReviews: Array.isArray(p.priorReviews) ? p.priorReviews : null,
        target: phaseTarget,
        itemCommand: phaseShow(p.stem) + ' --numbered',
        roadmapCommand: roadmapCommand,
        tagsCommand: phaseShow(p.stem) + ' --no-body',
        // Each phase unit binds the pin to ITS OWN target — never a shared or
        // wrong stem — so a roadmap sweep's phases each verify their own
        // checkout independently. The bare roadmap-body unit above gets none:
        // `rdm review source` requires a phase or task item and rejects a
        // roadmap (`resolve_review_source` in rdm-ext-worktrees/src/source.rs).
        sourceCommand: parsed.sourcePin ? planSourceCommand(phaseTarget, parsed.sourcePin, RDM, PROJ) : null,
        guidance: planGuidance(parsed, phaseTarget),
      })
    }
    return { units: units, skippedPhases: skippedPhases }
  }
  // phase or task — a single unit. Never reads a status field: an
  // explicitly-targeted single phase or task is reviewed whatever its status,
  // structurally exempt from the terminal-phase filter rather than exempted by a
  // conditional.
  const isTask = parsed.kind === 'task'
  const ident = isTask ? parsed.task : parsed.phase
  const unitTarget = isTask ? 'task/' + ident : 'phase/' + parsed.roadmap + '/' + ident
  return {
    skippedPhases: [],
    units: [
      {
        kind: parsed.kind,
        ident: ident,
        roadmap: parsed.roadmap,
        priorReviews: parsed.priorReviews,
        target: unitTarget,
        itemCommand: isTask
          ? RDM + ' task show ' + ident + PROJ + ' --numbered'
          : RDM + ' phase show ' + ident + ' --roadmap ' + parsed.roadmap + PROJ + ' --numbered',
        // A task has no parent roadmap, so no intent to inherit.
        roadmapCommand: isTask ? null : roadmapCommand,
        tagsCommand: (isTask ? RDM + ' task show ' + ident : RDM + ' phase show ' + ident + ' --roadmap ' + parsed.roadmap) + PROJ + ' --no-body',
        sourceCommand: parsed.sourcePin ? planSourceCommand(unitTarget, parsed.sourcePin, RDM, PROJ) : null,
        guidance: planGuidance(parsed, unitTarget),
      },
    ],
  }
}

// runPlanReviewDriver(args, deps) — the full plan-review orchestration.
//
// IT DISPATCHES FINDER, CONSOLIDATOR AND REFUTER AGENTS AND NOTHING ELSE. It
// reads no rdm document, resolves no model and performs no write: every read it used to make
// through a mechanical agent is now a command NAMED in a reviewer's prompt for
// that reviewer to run itself, and every write it used to make is returned as
// ready-to-run Bash for the orchestrator to run.
//
// Side effects reach it only through the injected `deps`:
//   deps.agent          — passed straight through to the review pipeline.
//   deps.parallel       — the per-unit fan-out primitive.
//   deps.log            — the log sink (optional; defaults to a no-op).
//   deps.runPlanReview  — an async runReview(context) from buildReviewPipeline
//                         ('plan'); optional — built from the review core when
//                         omitted (the Workflow runtime path).
//   deps.findModel / deps.verifyModel / deps.consolidateModel — judgment-site
//                         model ids; caller args win.
//   deps.findEffort / deps.verifyEffort / deps.consolidateEffort — judgment-site
//                         reasoning efforts; caller args win; absent means no
//                         `effort` key on any call.
//
// Returns the structured result the caller reports:
//   - implementation-plan: { kind, outcome, reason, summary, findings, record } plus, with a
//     `planSlug` and `persist` on, the `persistCommands`/`persistScript` ladder.
//     A plan review that throws with a `planSlug` and `persist` on returns
//     `outcome: 'escalated'` and its `failure`, with a ladder recording it.
//   - a failed unit, with `persist` on, is listed on `failedUnitPersist` with a
//     ladder recording its failure on the unit's own target.
//   - persisted targets: { kind, units:[…] } with a single phase/task target
//     also flattened onto { outcome, summary, findings, record, persistCommands, … }.
//     Nothing on the result writes to the reviewed item: the verdict is
//     recorded by running the persist ladder.
async function runPlanReviewDriver(args, deps) {
  const d = deps || {}
  const _parallel = d.parallel
  const _log = d.log || function () {}
  let _findModel = d.findModel
  let _verifyModel = d.verifyModel
  let _findEffort = d.findEffort
  let _verifyEffort = d.verifyEffort
  let _consolidateModel = d.consolidateModel
  let _consolidateEffort = d.consolidateEffort
  // The plan review IS the canonical pipeline — buildReviewPipeline('plan') from
  // the review core, with NO independent review logic in this driver. Which
  // reviewers run is decided there, from what this driver states about each
  // unit: its target kind, whether its parent roadmap records an Intent, and
  // the caller's `reviewers` override when one was given.
  const runPlanReview = d.runPlanReview || buildReviewPipeline('plan')

  const parsed = parsePlanArgs(args)
  const kind = parsed.kind
  if (parsed.findModel) _findModel = parsed.findModel
  if (parsed.verifyModel) _verifyModel = parsed.verifyModel
  if (parsed.findEffort) _findEffort = parsed.findEffort
  if (parsed.verifyEffort) _verifyEffort = parsed.verifyEffort
  if (parsed.consolidateModel) _consolidateModel = parsed.consolidateModel
  if (parsed.consolidateEffort) _consolidateEffort = parsed.consolidateEffort
  const reviewers = parsed.reviewers
  const persist = parsed.persist
  const persistOn = !!persist
  if (parsed.persistIgnored) {
    _log('plan-review: --implementation-plan with no planSlug has no persisted target — persist ignored')
  }
  // The wont-fix list is the ORCHESTRATOR's to supply: it is the one that can
  // run `rdm search "" --tag plan-review --status wont-fix --type task`. Absent
  // means suppress nothing, which is the safe direction — a finding that was
  // already dismissed is re-reported rather than a live one being hidden.
  const wontFixedTexts = Array.isArray(parsed.wontFixedTexts) ? parsed.wontFixedTexts : []

  // What every review of this run is given, whatever its document.
  const shared = {
    rules: parsed.rules,
    rdmBin: parsed.rdmBin,
    projectFlag: projectFlag(parsed),
    reviewers: reviewers,
    findModel: _findModel,
    verifyModel: _verifyModel,
    findEffort: _findEffort,
    verifyEffort: _verifyEffort,
    consolidateModel: _consolidateModel,
    consolidateEffort: _consolidateEffort,
  }

  // planPersistCommands(persistTarget, outcome, survivors, why, guidance, record) — THE ONE WRITER that
  // turns a plan-mode verdict into the exact command ladder recording it as a
  // REAL rdm review, so an agent's review is the same artifact a human's is. It
  // RUNS NOTHING: the ladder is returned on the unit result and the orchestrator
  // pastes it into Bash. A writer that throws (an unrepresentable target) logs
  // and yields null, leaving the outcome exactly as it was — a
  // review that could not be DESCRIBED is a lost audit trail, never a changed
  // verdict. `why` says why a review escalated and is recorded on it, in its summary
  // and one whole-document comment: `{ failure }`, the text of a unit or plan review
  // that threw, verbatim, or `{ cause }`, what a finished one leaves to a person.
  // `guidance` (`guidanceRecord`) is what the review records it was judged by; a
  // failed review has none. `record` is the account of every finding the review
  // produced (`recordWontFixed`'s), which a failed review has none of either.
  function planPersistCommands(persistTarget, outcome, survivors, why, guidance, record) {
    try {
      return persistReviewCommands(
        { mode: 'plan', outcome: outcome, survivors: survivors, ...why, ...(record ? { record: record } : {}) },
        persistTarget,
        { rdmBin: parsed.rdmBin, project: parsed.project },
        guidance ? { guidance: guidance } : undefined
      )
    } catch (e) {
      _log('plan-review: could not build the persist ladder for ' + persistTarget + ' (' + String((e && e.message) || e) + ')')
      return null
    }
  }

  // guidanceRecord(guidance, coverage) — the writer's `opts.guidance`: the
  // guidance the agents were handed, for the reviewers that were selected.
  function guidanceRecord(guidance, coverage) {
    return coverage ? { context: guidance, reviewers: coverage.selected } : null
  }

  // reviewUnit — run find → refute → filter for ONE review unit, drop anything
  // already resolved wont-fix, read the unit's prior round off the reviews the
  // caller supplied, and classify with the round cap.
  async function reviewUnit(unit) {
    // `acTable` holds the verdicts on the document's acceptance criteria; it is null for a
    // unit whose reviewers include none that judges them, as a roadmap body's.
    const { survivors: rawSurvivors, acTable, consolidation, coverage, record: rawRecord } = await runPlanReview({
      ...shared,
      target: unit.target,
      itemCommand: unit.itemCommand,
      roadmapCommand: unit.roadmapCommand,
      sourceCommand: unit.sourceCommand,
      tagsCommand: unit.tagsCommand,
      phaseCommands: unit.phaseCommands,
      guidance: unit.guidance,
      // The unit's own document kind selects its default reviewer set, so a
      // sweep reviews the roadmap body and each phase against the item-document
      // rubric's own rows. `intentRecorded` is stated only for a unit that HAS
      // a parent roadmap — a phase, single or in a sweep.
      targetKind: unit.kind,
      intentRecorded: unit.kind === 'phase' && parsed.intentRecorded === true,
    })
    const { survivors, record } = recordWontFixed(rawSurvivors, rawRecord, wontFixedTexts)
    // `roundUnknown` distinguishes a caller who supplied no `priorReviews` at
    // all (`null` — cannot know the round) from one who supplied `[]` (looked,
    // found none — genuinely round 1). Computed here, off the RAW
    // `unit.priorReviews`, rather than inside `priorRoundFromReviews` — that
    // helper's contract stays "how many rounds", the same non-array-fails-
    // toward-0 shape it always had; this is a second, independent read of the
    // same input for visibility only. See roundUnknownClause and the
    // "review-derived round channel" comment block above.
    const roundUnknown = !Array.isArray(unit.priorReviews)
    const prior = { round: priorRoundFromReviews(unit.priorReviews), findings: priorFindingsFromReviews(unit.priorReviews) }
    const round = prior.round + 1
    const rulesBefore = priorRules(unit.priorReviews)
    const outcome = classifyRoundOutcome(round, survivors, rulesBefore, coverage)
    const partition = partitionRepeats(survivors, prior.findings)
    return {
      unit: unit,
      survivors: survivors,
      outcome: outcome,
      cause: outcome === 'escalated' ? escalationCause(round, survivors, rulesBefore, coverage) : '',
      round: round,
      roundUnknown: roundUnknown,
      newlyReported: partition.fresh,
      repeats: partition.repeats,
      acTable: acTable || null,
      consolidation: consolidation || null,
      coverage: coverage || null,
      record: record,
      // A reviewer that did not participate is named in the SUMMARY STRING, not
      // only in the machine-readable `coverage` key, so a plan review that ran
      // 2 of 3 reviewers can never read like a complete one. Empty on a complete
      // run, so a healthy unit's summary is byte-unchanged.
      summary: summarizeFindings(survivors) + coverageSummaryClause(buildReviewCoverage([coverage], null)),
    }
  }

  // ------------------------------------------------------------------ implementation-plan
  // THE GRADED DOCUMENT IS THE PLAN ITSELF, read by the reviewers from the
  // command their prompt names — `plan show <planSlug>` for a persisted plan,
  // `cat -n <planFile>` for a free-form one. Exactly one of the two is set: parse
  // time refuses both and refuses neither, so there is always a document and it
  // is never ambiguous which. The ITEM the plan implements is reachable only as
  // REFERENCE (`implementsCommand`, when the caller named it): the
  // `confirmation` reviewer reads its acceptance criteria to check that the plan
  // says how each will be confirmed, and the prompt says the item is not under
  // review. Line spans still come only from the numbered plan. The persist ref
  // is DERIVED from the same `planSlug`, so the graded document and the recorded
  // verdict cannot name different documents.
  //
  // No act step.
  if (kind === 'implementation-plan') {
    const slug = parsed.planSlug
    const file = parsed.planFile
    const planTarget = slug ? 'plan/' + slug : 'the implementation plan at ' + file
    // parsePlanArgs already refused a pin with no `sourceItem` to bind it to
    // (source is pinned but neither `task` nor `roadmap`+`phase` was given), so
    // by construction `parsed.sourceItem` is non-null whenever `sourcePin` is.
    const sourceCommand = parsed.sourcePin
      ? planSourceCommand(parsed.sourceItem, parsed.sourcePin, parsed.rdmBin, projectFlag(parsed))
      : null
    // The item this plan implements, named by the SAME identifiers `sourceItem`
    // is built from — `task`, or `roadmap` + `phase` — and read un-numbered:
    // it is reference material, so no finding takes a line span from it. Null
    // when the caller named no item; `confirmation` then works from the
    // criteria the plan itself restates.
    const implementsCommand = parsed.task
      ? parsed.rdmBin + ' task show ' + parsed.task + projectFlag(parsed) + ' --format json'
      : parsed.roadmap && parsed.phase
      ? parsed.rdmBin + ' phase show ' + parsed.phase + ' --roadmap ' + parsed.roadmap + projectFlag(parsed) + ' --format json'
      : null
    // An implementation plan has no tags of its own; the item it implements does.
    const tagsCommand = implementsCommand ? implementsCommand.replace(/ --format json$/, ' --no-body') : null
    const guidance = planGuidance(parsed, slug ? planTarget : null)
    let planReview
    try {
      planReview = await runPlanReview({
        ...shared,
        target: planTarget,
        // The graded plan is read LINE-NUMBERED, like every unit's own
        // document: `plan show --numbered`, or `cat -n` for a free-form file
        // (BSD and GNU both print `%6d<TAB>`, the shape `show --numbered`
        // prints). A free-form plan is never persisted, so its spans are only
        // reported. The parent roadmap read below stays un-numbered.
        itemCommand: slug
          ? parsed.rdmBin + ' plan show ' + slug + projectFlag(parsed) + ' --numbered'
          : 'cat -n -- ' + shellQuote(file),
        roadmapCommand: parsed.roadmap
          ? parsed.rdmBin + ' roadmap show ' + parsed.roadmap + projectFlag(parsed) + ' --format json'
          : null,
        implementsCommand: implementsCommand,
        sourceCommand: sourceCommand,
        tagsCommand: tagsCommand,
        guidance: guidance,
        targetKind: 'implementation-plan',
      })
    } catch (e) {
      // A FAILED PLAN REVIEW IS RECORDED when there is a target to record it
      // against: a `request-changes` review on `plan/<slug>` naming the failure
      // verbatim. With no slug or persist off there is none, so it propagates.
      if (!(slug && persistOn)) throw e
      const failure = String((e && e.message) || e)
      _log('plan-review (implementation-plan): escalated — plan review failed: ' + failure)
      const failedResult = {
        kind: 'implementation-plan',
        planSlug: slug,
        outcome: 'escalated',
        failure: failure,
        summary: 'plan review failed: ' + failure,
        findings: [],
      }
      const failedLadder = planPersistCommands('plan/' + slug, 'escalated', [], { failure: failure })
      if (failedLadder) {
        failedResult.persistCommands = failedLadder
        failedResult.persistScript = failedLadder.join('\n')
      }
      return failedResult
    }
    const { survivors: rawSurvivors, consolidation, coverage, record: rawRecord } = planReview
    const { survivors, record } = recordWontFixed(rawSurvivors, rawRecord, wontFixedTexts)
    // classifyPlanOutcome, NOT classifyRoundOutcome: the round cap stays out of
    // this mode, where the bound is the orchestrator's own revise budget.
    const rulesBefore = priorRules(parsed.priorReviews)
    const outcome = classifyPlanOutcome(survivors, rulesBefore, coverage)
    const cause = outcome === 'escalated' ? planEscalationReason(survivors, rulesBefore, coverage) : ''
    const planSummary = summarizeFindings(survivors) + coverageSummaryClause(buildReviewCoverage([coverage], null))
    _log('plan-review (implementation-plan): ' + outcome + ' — ' + planSummary)
    const planResult = {
      kind: 'implementation-plan',
      outcome: outcome,
      reason: cause ? gateFor('plan', outcome).reasonPrefix + ' ' + cause : '',
      summary: planSummary,
      consolidation: consolidation || null,
      coverage: coverage || null,
      findings: survivors,
      // Returned, not only persisted: a plan in a file has no target to persist
      // to, so this result is the only place its dropped findings are kept.
      record: record,
    }
    // PRESENT ONLY WHEN THEY EXIST, so a free-form run's returned shape stays
    // minimal. Exactly one of the two is ever set, and it names
    // the document the reviewers were told to read — so a caller reading the
    // result can always say WHAT was graded.
    if (slug) planResult.planSlug = slug
    if (file) planResult.planFile = file
    if (slug && persistOn) {
      const ladder = planPersistCommands('plan/' + slug, outcome, survivors, { cause: cause }, guidanceRecord(guidance, coverage), record)
      if (ladder) {
        planResult.persistCommands = ladder
        planResult.persistScript = ladder.join('\n')
      }
    }
    return planResult
  }

  // ------------------------------------------------------------------ persisted targets
  const built = buildReviewUnits(parsed)
  const units = built.units
  // The phases the roadmap-wide sweep excluded as terminal (done/wont-fix) —
  // always an array. Reported on `result.skippedPhases`, the aggregate
  // `result.summary` and the final log line; never dropped silently.
  const skippedPhases = built.skippedPhases || []

  // Review each unit independently (parallel per-unit fan-out — a phase's
  // outcome never changes a sibling's). A single phase/task target is a
  // one-element list.
  // A thrown thunk is CAPTURED, not left to `parallel()` to degrade to null, so
  // the failure text survives to be recorded on the unit's persisted review.
  const results = await _parallel(
    units.map((u) => () => reviewUnit(u).catch((e) => ({ unit: u, error: String((e && e.message) || e) })))
  )

  const reported = []
  // Units whose thunk yielded nothing. `parallel()` degrades a thrown thunk to
  // null, so a unit can vanish here for a reason this driver never sees. It is
  // NOT "nothing to report": a sweep that lost every unit would otherwise read
  // exactly like one that reviewed every unit cleanly. Named on the result and
  // in the summary so the two can never be confused again.
  const failedUnits = []
  // With persist on, each failed unit's failure is recorded as a
  // `request-changes` review on the unit's own target — the ladder is returned
  // here, one entry per failed unit.
  const failedUnitPersist = []
  for (let i = 0; i < results.length; i++) {
    const r = results[i]
    if (!r || r.error !== undefined) {
      const u = (r && r.unit) || units[i]
      const ident = u ? u.kind + '/' + u.ident : 'unit ' + (i + 1)
      failedUnits.push(ident)
      _log('plan-review (' + ident + '): the review produced no result — this unit was NOT reviewed')
      if (persistOn && u) {
        const failure = r && r.error ? r.error : 'the review produced no result'
        const ladder = planPersistCommands(persistTargetFor(u, persist, units.length), 'escalated', [], { failure: failure })
        const entry = { kind: u.kind, ident: u.ident, failure: failure }
        if (ladder) {
          entry.persistCommands = ladder
          entry.persistScript = ladder.join('\n')
        }
        failedUnitPersist.push(entry)
      }
      continue
    }
    const u = r.unit
    const gate = gateFor('plan', r.outcome)

    // The persist ladder for this unit, BUILT and returned, never run.
    const unitPersist = persistOn
      ? planPersistCommands(persistTargetFor(u, persist, units.length), r.outcome, r.survivors, { cause: r.cause }, guidanceRecord(u.guidance, r.coverage), r.record)
      : null

    // Only `escalated` carries a reasonPrefix in plan mode.
    const reason = gate.reasonPrefix ? gate.reasonPrefix + ' ' + r.cause : ''
    const reportedUnit = {
      kind: u.kind,
      ident: u.ident,
      roadmap: u.roadmap,
      outcome: r.outcome,
      round: r.round,
      roundUnknown: r.roundUnknown,
      newlyReported: r.newlyReported,
      repeats: r.repeats,
      status: gate.status,
      reason: reason,
      summary: r.summary,
      acTable: r.acTable,
      consolidation: r.consolidation || null,
      coverage: r.coverage || null,
      findings: r.survivors,
      record: r.record,
    }
    // The ROUND AUDIT NOTE, rendered and returned rather than written: appending
    // it to the item body is a read-modify-write, which belongs to the
    // orchestrator like every other write. Present only on a non-`reviewed`
    // outcome, which is when a round is worth recording — including a round with
    // zero surviving findings, since a round-3 escalation must still be capped.
    if (r.outcome !== 'reviewed') {
      reportedUnit.roundNote = formatRoundNote(r.round, r.outcome, r.survivors)
    }
    if (unitPersist) {
      reportedUnit.persistCommands = unitPersist
      reportedUnit.persistScript = unitPersist.join('\n')
    }
    // Clause order is FIXED: summarizeFindings → coverage clause (inside
    // r.summary) → round-unknown clause.
    reportedUnit.summary = r.summary + roundUnknownClause(reportedUnit)
    reported.push(reportedUnit)
    _log('plan-review (' + u.kind + '/' + u.ident + '): ' + r.outcome + ' — ' + reportedUnit.summary)
  }

  const skippedClause = formatSkippedPhasesClause(skippedPhases)
  // Attached to every summary a unit-failure can reach, so "reviewed nothing"
  // can never present as "found nothing". Empty on a healthy run, so a healthy
  // run's summary is byte-unchanged.
  const failedClause = failedUnits.length
    ? ' [' + failedUnits.length + ' unit(s) NOT reviewed: ' + failedUnits.join(', ') + ']'
    : ''
  const result = {
    kind: kind,
    units: reported,
    skippedPhases: skippedPhases,
    // Always present (an array, never undefined): a caller deciding whether a
    // sweep covered its phases must not have to tell absent from zero.
    failedUnits: failedUnits,
  }
  // Present whenever persist is on (an array, `[]` on a healthy run).
  if (persistOn) result.failedUnitPersist = failedUnitPersist
  if (kind !== 'roadmap' && reported.length === 1) {
    // Flatten a single phase/task target onto the top-level result.
    result.outcome = reported[0].outcome
    result.reason = reported[0].reason
    result.summary = reported[0].summary + failedClause
    result.acTable = reported[0].acTable
    result.consolidation = reported[0].consolidation
    result.coverage = reported[0].coverage
    result.findings = reported[0].findings
    result.record = reported[0].record
    if (reported[0].roundNote) result.roundNote = reported[0].roundNote
    if (reported[0].persistCommands) {
      result.persistCommands = reported[0].persistCommands
      result.persistScript = reported[0].persistScript
    }
  }
  if (kind === 'roadmap') {
    result.summary = 'plan-review (roadmap): ' + reported.length + ' unit(s) reviewed' + skippedClause + failedClause
  }
  // A single-unit target that produced NO reported unit has no flattened
  // summary of its own, and would otherwise return with none at all. Give it
  // the failure, so the one shape where the loss is total is also the one that
  // says so loudest.
  if (!result.summary && failedUnits.length) {
    result.summary = 'plan-review (' + kind + '): 0 unit(s) reviewed' + skippedClause + failedClause
  }
  // A single phase/task target whose one unit failed: its failure ladder is the
  // result's own, flattened like a reviewed unit's would be.
  if (kind !== 'roadmap' && reported.length === 0 && failedUnitPersist.length === 1) {
    const f = failedUnitPersist[0]
    result.outcome = 'escalated'
    result.failure = f.failure
    if (f.persistCommands) {
      result.persistCommands = f.persistCommands
      result.persistScript = f.persistScript
    }
  }
  _log(
    'plan-review (' + kind + '): ' + reported.length + ' unit(s) reviewed' + skippedClause + failedClause
  )
  return result
}

// >>> plan-review-driver:end <<<

// Node-only exports for the verify harness. NOT part of the copied block — the
// marker END is above this line, so a copy never carries these.
export {
  resolveRdmBin,
  parseProjectArg,
  projectFlag,
  planSourceCommand,
  parsePlanArgs,
  buildReviewUnits,
  runPlanReviewDriver,
  roundUnknownClause,
  resolvePersistArg,
  persistTargetFor,
  priorRoundFromReviews,
  priorFindingsFromReviews,
  priorRules,
  formatRoundNote,
  findingSignature,
  partitionRepeats,
  suppressWontFixed,
  recordWontFixed,
  wontFixOverlapMatches,
  classifyRoundOutcome,
  TERMINAL_PHASE_STATUSES,
  isTerminalPhaseStatus,
  formatSkippedPhasesClause,
};
