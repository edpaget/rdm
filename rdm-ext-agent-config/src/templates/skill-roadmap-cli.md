---
name: rdm-roadmap
description: Create an rdm roadmap with phases for a topic
{{claude}}allowed-tools:
  - Read
  - Bash
  - Glob
  - Grep
  - AskUserQuestion
{{/}}---

{{pi}}`$ARGUMENTS` in this skill is the text typed after `/skill:rdm-roadmap`, or the `args` given to `Skill`. It stands below the skill.

{{/}}Create an rdm roadmap with phases for the topic described in `$ARGUMENTS`.

## Steps

1. **Explore the codebase** to understand the current state relevant to `$ARGUMENTS`. Read key files, search for related code, and build context. Also run `rdm search <topic> {proj_flag}` for related existing plan items — an overlapping roadmap, phase, or task you should link to or build on rather than duplicate.
2. **Interview the operator — human-in-the-loop only.** Before designing phases, run a short, bounded interview so the plan is shaped by the operator's actual intent instead of being reconciled against it afterward:
   - Ask at most 3-5 questions, one at a time, selected by impact x uncertainty — only where the answer would change how the work is broken into phases.
   - Each question is closed-form: 2-4 mutually exclusive options with a recommended default, or a short answer with a suggested value, so the operator can reply in one token. {{claude}}Use the question-asking tool available in your environment (e.g. `AskUserQuestion`, granted in this skill's `allowed-tools`).{{/}}{{pi}}Ask it in your reply, then stop and wait for the answer.{{/}}
   - Cover, in priority order: the goal as an observable end state; what is explicitly NOT wanted; and one operator-testable "done looks like" signal. Stop as soon as all three are unambiguous — don't ask a fourth question just to reach the cap.
   - Terminate early the moment the operator signals they're finished ("done", "that's it", "no more").
   - Record every answer **verbatim** under `Interview.` in a `## Intent` section — never a paraphrase.
   - Structure the `## Intent` section using this canonical grammar — the labels are literal, filled in verbatim:
     ```markdown
     ## Intent

     **Goal.** <the outcome wanted, as an observable end state — not the mechanism>

     **Non-goals.**
     - <explicitly out of scope>

     **Done looks like.**
     - <WHEN <situation> THEN <observable outcome>>

     **Interview.** (captured YYYY-MM-DD)
     - Q: <question asked> → A: <operator's answer, verbatim>
     ```
     `Non-goals`, `Interview`, and an optional `Open` list may be absent. `Goal` and `Done looks like` are what make a section count as captured rather than present-but-empty.
   - An unresolved high-impact question goes under `Open`, never guessed at.
   - If the operator does not engage, or this skill is running with no human in the loop, write `(not captured)` as the whole `## Intent` section rather than inventing intent.
3. **Design phases** that break the work into independently deliverable increments. Each phase should produce a working, testable result. First run `rdm guidance show --stage plan --path <path> {proj_flag}`, with one `--path` for each file or directory the roadmap will touch. Read the whole output, opening the file when the tool saves it to one, and follow it; do not restate it in the roadmap or its phases. No document printed means none applies. If the command fails, go on without it and tell the operator.
4. **Create the roadmap**, including the `## Intent` section (or the literal `(not captured)`) captured above in the body: `rdm roadmap create <slug> --title "Title" --body "Summary.

## Intent
<captured section>" --tags <tag1>,<tag2> --no-edit {proj_flag}`

   If the roadmap already exists (e.g. you're re-running this skill against one created earlier), read its current body, splice in the `## Intent` section, and write the whole body back instead — bodies are whole-document-authoritative, there is no patch/diff mechanism: `rdm roadmap update <slug> --body "<full updated body>" --no-edit {proj_flag}`.
5. **Create each phase** with Context, Approach, and Acceptance Criteria in the body. `## Approach` is the strategy or design principle guiding the work — the high-level approach, key architectural decisions, and why this approach over alternatives — not a numbered step list; implementation detail is derived downstream by whoever carries the phase out. Follow the "Authoring rules" below, for the sections and for each criterion:
   ```bash
   rdm phase create <slug> --title "Phase title" --number <n> --tags <tag> --no-edit --roadmap <roadmap-slug> {proj_flag} <<'EOF'
   ## Context
   Why this phase exists and what it builds on.

   ## Approach
   The strategy or design principle guiding the implementation — not a step list.

   ## Acceptance Criteria
   - [ ] Criterion one
   - [ ] Criterion two
   EOF
   ```

   The slug is the phase's file name (`<slug>.md`) and its stem; the number is only its `phase:` field. A slug of `roadmap`, a number, or one starting `phase-<n>-` is refused. Existing `phase-<n>-<slug>` stems keep resolving, and a legacy-spelled identifier also finds a bare `<slug>` phase.
6. **Land the batch**: `rdm commit -m "feat(plan): add <roadmap> roadmap"` — one commit for the roadmap and all its phases.
7. **Verify** the roadmap looks correct: `rdm roadmap show <slug> {proj_flag}`

## Authoring rules

<!-- rdm:authoring:begin (fixed content shipped with this skill — rendered at release time from rdm's own canonical review source; do not hand-edit this region, pick up upstream changes via the next rdm agent-config regeneration) -->

**A roadmap body** has these sections:

- `## Intent`: `**Goal.**`, one observable end state and why it matters, not the mechanism; optional `**Non-goals.**`; `**Done looks like.**`, signals of the form "WHEN <situation> THEN <observable outcome>"; optional `**Interview.**`, the questions asked with their verbatim answers; and optional `**Open.**`, the questions nobody has answered. When nobody was asked, `(not captured)` is the whole section.
- `## Context`, optional: background.

**A phase body** has these sections:

- `## Context`: why the phase exists and what it builds on.
- `## Approach`: the strategy, the key decisions with their reasons, and any work that is deliberately deferred. It is not a list of steps.
- `## Acceptance Criteria`: one bullet for each criterion.

A tool may have appended `## Key code`, `## Estimate` or `## Plan Review Round <N> — <outcome>`. Those are not the author's.

**An acceptance criterion** says what a command or a test can show once the work is done:

1. **One observable outcome, in positive form.** Good: "The search index holds every record a user can see." Bad: "Do not introduce race conditions."
2. **Its own bound.** The text says where the criterion ends. Good: "A query over 10,000 records returns in under 100 ms." Bad: "The search is fast."
3. **Shown within the work itself.** Judging it needs nothing that happens later or that somebody else does. Good: "Importing an empty file exits 1 and names the file." Bad: "The next release has no incident."
4. **Only what is delivered.** A known gap is declared in the Approach and not as an exception in the criterion. Good: "The query API supports equality and range operators." Bad: "The query API supports every operator except regex, which comes later."

**Five shapes to avoid**, because no command demonstrates the outcome they claim:

- **Test or section number**: "Section 4 of the checks passes" names the check and not the behaviour it shows.
- **Commit or changelog hygiene**: "The change is one commit with a changelog entry."
- **Document wording**: "The guide explains the new option."
- **File count**: "At most five files change."
- **Record of a past event**: "The previous phase was approved." If that did not happen, no work can make it true.

<!-- rdm:authoring:end -->

## Guidelines

- Aim for 2–6 phases per roadmap
- Each phase should be independently deliverable and testable
- Include Context, Approach, and Acceptance Criteria in every phase body
- Order phases so each builds on the previous one
- To add a phase mid-sequence, create it with `--number <n>` (later phases
  shift up); to reorder, `rdm phase renumber <stem> --to <n>` or
  `rdm phase renumber --order <stem>...`; to divide an oversized phase found
  by plan review, `rdm phase split <stem> --slug <new> --title "..." --body "..."`.
  None renames a file or breaks a link.
- Use clear, descriptive slugs (e.g., `add-caching`, `migrate-auth`)
- Tag the roadmap and phases so related work is findable. Use lowercase
  kebab-case (`auth`, `tech-debt`); prefer existing tags — check with
  `rdm search "" --tag <candidate> {proj_flag}` before inventing a new one.
- Link related existing items in Context/Intent prose using `rdm:roadmap/<slug>`,
  `rdm:phase/<roadmap>/<stem>`, `rdm:task/<slug>` — check with `rdm search` first
  (step 1), never invent a slug.
