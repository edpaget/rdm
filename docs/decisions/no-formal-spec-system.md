# rdm has no formal system for specs

| | |
|---|---|
| **Decided** | 2026-12-23 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/specs-and-standards.md` |

## Decision

A spec is a plain markdown document in the source repository. rdm has no entity, format, status or requirement number for one.

- **Documents do not depend on the code.** They describe behavior and name no code.
- **Code cites the document,** in a comment that names the section and says how the code does what it says. [Citations](../specs/plan-data/citations.md) describes this, and [Tours](../specs/plan-data/tours.md) how a change is read in the order of the sections it cites.
- **Nothing gates on it.** A missing or broken citation is reported. It never stops a landing or a status.

## Why

rdm records changes. Once a roadmap has landed, nothing says what the system does now, and the next roadmap works it out from the code again. That need is real, and documents that are current and linked from the code meet it.

What the operator turned down is the machinery around them. The evidence on both sides:

| Evidence | Points to |
|---|---|
| In a controlled study, agents that cited a requirement on every line passed as many tests as before, and 86 to 88% of invented requirements were exposed, against none without citations (arXiv 2606.30689) | Citations from code |
| Links between requirements and code made maintenance faster and more correct (Mäder and Egyed, 2015; Rempel and Mäder, 2017) | Links |
| Agents seldom notice that a task is underspecified, and gain much from clarification (Ambig-SWE; ClarifyGPT) | Stating behavior |
| Files of standing context raise cost without reliably helping agents (ETH, 2026) | Short documents, read when needed |
| One practitioner wrote 238 specs, one for each feature, and never read one again. Agent OS dropped its spec templates in version 3 and kept its standards | No spec for each change |
| OpenSpec, Spec Kit and Kiro came to keep one current document for each capability | Specs by capability |
| Python, Rust, TC39 and Kubernetes separate the proposal, which is history, from the reference, which is current | Specs apart from roadmaps |

No study tests a lasting layer of specs above plans, or whether a tour helps a reader. Using them on rdm is the experiment.

A citation is a claim and not proof. A reviewer still judges whether the code does what the section says, and invented code that cites nothing can still be missed.

## Rejected

The proposal had asked for:

- a spec format with a status and numbered requirements, `R1`, `R2` and so on;
- roadmaps that list the specs they change, each at a recorded commit;
- marking a link as suspect when its spec changes afterwards, as the requirements tool DOORS does;
- refusing to land a roadmap that did not touch the specs it listed;
- a spec stored in the plan repo, and code generated from specs.

## What would reopen this

None was recorded. The case the proposal left open is a project whose one capability spans several source repositories, which gives its spec no single home.
