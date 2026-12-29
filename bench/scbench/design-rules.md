---
title: Design rules
kind: architecture
stages: [plan, implement, review]
---

These rules are about how code grows. They hold for new code and for the code a change touches.

### DESIGN-1 — A function makes one kind of decision

Choosing what to do, doing it, and choosing how the result looks are different kinds of decision. When a function comes to make a second kind, move one of the two into a function of its own.

### DESIGN-2 — A new case reshapes the code it joins

Before you add a case to code that already tells cases apart, restructure that code so that the case fits in without one more branch or flag. Give the cases a common form, or give each its own function and choose between them in one place. This is part of the feature, not work for later.

### DESIGN-3 — Reading input, working on it and writing output are kept apart

One part reads and checks the input and turns it into the program's own data. Another works on that data, and does not know where it came from or how it will be shown. A third writes the result.

### DESIGN-4 — Each rule and each format is defined in one place

A rule the program follows, or a format it reads or writes, has one definition, and all code that needs it uses that one. When a second place needs it, call the definition or move it to where both can reach it. Do not write it again.
