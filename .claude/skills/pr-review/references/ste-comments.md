# STE rules for posted review comments

Posted comments follow ASD-STE100 (Simplified Technical English), as `docs/architecture/design-review-checklist.md` does. `scripts/ste-lint.sh` checks the mechanical rules. It cannot certify STE. Read each comment once more before you post it.

## Rules

- One sentence gives one instruction or one fact.
- A sentence has at most 25 words. An instruction has at most 20.
- A paragraph has at most 6 sentences.
- A requirement uses `must`. A prohibition uses `must not`. A possibility uses `can`. Do not use `should`, `could`, `would`, `might`, `may` or `ought`.
- Use the active voice and the present tense.
- Use one word for one meaning. Take the term from the glossary at the end of the design-review checklist, or from the code. Write each code name in backticks.
- Do not use contractions. Do not use `e.g.`, `i.e.`, `etc.` or `and/or`.
- Do not use idioms or phrasal verbs when a plain verb exists.
- Name the thing. Write `the release path`, not `it`, when `it` can mean two things.

## Shape of one comment

1. The label in bold: `**Required.**`, `**Question.**` or `**Note.**`
2. The claim: what is wrong, in one sentence.
3. The evidence: the file and line, the command and its output, or the plan step that the code does not meet.
4. The required change: what the author must do.

A `Question.` has no required change. It asks one thing that the author can answer in one sentence.

## Example

```
**Required.** `decode` calls `kernel()` at `kernel/src/syscall/ipc.rs:40`.
The syscall-edge invariant says that `decode` is pure and never calls the kernel (`docs/architecture/syscall-edge.md`).
Move the call into the `hosts.rs` struct of the domain.
```

## The summary

- Line 1 gives the verdict: `No required findings.` or `N required findings.`
- Then list what you checked, in one sentence each.
- Then list what you did not check, in one sentence each.
- Do not write `approved`. The review event is always `COMMENT`.
