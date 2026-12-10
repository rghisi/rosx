---
name: design-review
description: Find the architecture docs and checklist sections that apply to your change. Use before you change a subsystem, a trait boundary, a crate dependency or a wire format, and again before you commit or open the PR.
---

# design-review

The rules live in `docs/architecture/design-review-checklist.md` and in the architecture docs. This skill finds the ones that apply to your change. It does not copy them.

## Before you change code

1. Run `bash .claude/skills/design-review/scripts/docs-for.sh [base] [head]`. The base defaults to `main`. Without a head, the script reads your working tree. With a head revision, it reads that revision, which is what a review needs. The script lists:
   - the architecture docs for the files you changed
   - the checklist sections that apply
   - the stop-and-ask triggers that the changed paths fire
   - the changed files that no doc covers
2. Read the invariants at the top of each listed architecture doc. Read each listed checklist section.
3. Write one line per applicable invariant and rule in the impl file under `Decisions taken`. Name the code that must keep it true.
4. If a trigger fires, check it against the real change. A path match is not proof. If the change is an ABI or wire change, a new third-party dependency, a wider 486 floor or a broken invariant, stop and ask the maintainer before you write code. The full list is in `AGENTS.md`, section Autonomy.
5. A file with no map entry has no doc by path. Decide which doc owns it. Add a line to `references/subsystem-map.tsv` in the same commit if a doc owns it.

## Before you commit and before the PR

1. Run the script again. Your change can touch more files than at the start.
2. Update each doc whose claim your change makes false, in the same commit. A claim in a document is a contract.
3. Answer the seven questions in the "Review questions" section of the checklist. Write the answers in the impl file.
4. State what you did not run. Unit tests are not the QEMU suites. Name each suite that passed.
5. A behavior change needs a new measurement on both architectures. A number in a plan, a PR description and a pinned test changes in the same series of commits.

## Keep the map true

`references/subsystem-map.tsv` has one line per path glob: the glob, the docs and the checklist section numbers. Add a line when you add a crate, a directory or an architecture doc. A glob uses bash `[[ == ]]` rules, and `*` also matches `/`.
