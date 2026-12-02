# Style for AI-targeted documentation

Status: trial. Applied first to `scheduling-and-interrupts.md`. Judge it by that file before you spread it.

This guide is STE-inspired (ASD-STE100). It is not STE-compliant: there is no approved dictionary and no checker. Do not claim compliance.

## Invariants

- Rules are imperative, active and one per bullet.
- A sentence states one idea and has at most 25 words (at most 20 in a procedure).
- One term names one concept. Use the same term in every file.
- Code identifiers, paths, syscall names and log tags are technical names. Write them in backticks and never rewrite them.
- A rewrite never changes meaning. If a sentence is unclear, ask before you "fix" it.

## Rules

1. Put the rule first, then the reason in a separate sentence.
2. Use the active voice. Write "The driver calls `IrqClear`", not "`IrqClear` is called".
3. Use an imperative for a rule: "Do not unmask a level-triggered line before `IrqClear`".
4. Avoid noun stacks of more than three words. Use a short phrase with "of" or "for".
5. Avoid idioms, "etc.", and "and/or". Say "must" for a requirement. Say "may" only for a permission.
6. Give a full list, not a semicolon chain. A list item is a full sentence or a plain noun phrase.
7. Link a plan or a rationale file in its own sentence at the end of a paragraph.
8. Do not write a new term when a canonical one exists. Add a new term to the glossary below first.

## Glossary of canonical terms

| Term | Meaning | Do not use |
|---|---|---|
| forced context switch | a task switch that the kernel starts and the task did not request | preemption (as a noun for the event) |
| decision point | the single place that decides a forced context switch: `Kernel::maybe_resched()` | resched site |
| waker | code that makes a task runnable | notifier |
| level-triggered line | an IRQ line that stays asserted until the device is cleared | event IRQ |
| edge registration | an IRQ registration that unmasks automatically after dispatch (timer, keyboard) | auto-unmask line |
| tripwire | a runtime check whose message must stay silent in a healthy kernel | assertion (for this use) |

Add a row when a rewrite finds a term used with two meanings.
