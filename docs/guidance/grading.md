---
title: How findings are graded
kind: premise
stages: [plan, implement, review]
---

### GRADE-1 — Frontmatter key order carries no meaning

The keys of a document's frontmatter may be read and written in any order. That a change reorders them is not a defect.

### GRADE-2 — A change in output is not a defect

Only the plan-repo file format is binding: a document an earlier rdm wrote must keep loading, and its meaning must not change. What rdm prints, as text or as JSON, may change in any release, so that a change alters it is not a defect in itself. Output that states something false is still a defect, and a user-visible change still needs its changelog entry.
