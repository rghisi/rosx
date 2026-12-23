---
name: new-plan-step
description: Run a plan from plans/ step by step. Use when you write a plan, start or resume plan work, finish a step or commit, or run a benchmark.
---

# new-plan-step

The `plan-feature` skill starts a plan and opens its PR. The `execute-plan` skill takes a plan PR over and runs it. This skill holds the shared rules that both use.

A plan is `plans/<slug>.md`. Its evidence log is `plans/<slug>-impl.md`. Each step is one reviewable commit with the gate green.

## Write a plan

1. Copy the layout of `references/plan-template.md`. Write the base commit and mark every claim you did not verify as **Unverified:** with the command that settles it.
2. Start with M0: characterisation tests that pass on the unchanged code. End with V: the merge evidence.
3. Create the evidence log: `bash .claude/skills/new-plan-step/scripts/new-impl.sh <slug> "<Title>"`. It fills in the base commit, the host and the toolchain.

## Start or resume

1. Run `bash .claude/skills/new-plan-step/scripts/resume.sh <PR number|branch>`. It fetches the branch, checks it out, fast-forwards it, refuses a dirty tree and prints the base, the plan and impl files and the docs that apply. A session can open on a stale detached HEAD where the plan file does not exist. Read the plan only after the script ran.
2. Read the plan, its impl file and `docs/architecture/design-review-checklist.md`. Read each architecture doc that the script lists.
3. Proceed without asking when a written invariant, a gate or an existing pattern covers the choice.
4. Stop and ask only for: breaking an invariant or the architecture principles; a new third-party dependency; an ABI or wire change in `system` or `protocol/*`; widening the 486 feature floor; a claim that needs hardware evidence; deleting user data or history; anything outward-facing beyond the working branch.

## Do one step

1. Follow the plan. Write each deviation and each open choice in the impl file under `Decisions taken`.
2. A choice that is not needed now becomes a file in `docs/decisions/` with `status: open` and a `revisit-when` trigger. Work continues on the chosen default.
3. Work you notice that is out of scope becomes a file in `docs/todo/`. Delete the file in the commit that completes the work.
4. Run `cargo xtask check` through the `xtask-verify` skill. Write every acceptance command that fails on its first run in the friction log.
5. Fix a gate failure at its cause. Never skip, loosen or quarantine a gate.
6. Record each new `unsafe` token as the `record-unsafe-or-baseline-raise` skill says.
7. Write the milestone in the impl file: the edits, the exact command, the result and what it proves. Name a behaviour or size claim together with the check that pins it, and run that check against the real entity.

## Commit and push

1. Commit when `cargo xtask check` is green. Write a short imperative subject that names the plan's step — the step-name prefix (`M1: pin the behaviour`) is the permitted form of the no-message-prefix rule, and `plan-table.sh` matches step tokens in the subject only, so a step named only in the body counts for no step. Other message prefixes stay forbidden. The body says why. End the message with the attribution lines your harness requires.
2. Push to the working branch. Never create a PR unless the user asks. PR descriptions follow `.github/pull_request_template.md`.
3. Write the commit SHA of a milestone in the impl file in the next commit.

## Benchmarks

Each time a benchmark runs, write these in the plan's impl file and in the PR description:

- its values
- the commit SHA of each tree
- the percent difference against the baseline

If a difference is more than the limit in the plan (5% when the plan gives none), write this line next to the values in both places: `WARNING: threshold exceeded: <row>, <arch>, <percent> (limit <n>%)`. Continue the work. The reviewer decides in code review.

## End of every step

Load the `retro` skill and run its step-end mode. Report with the step's commit:

- `Friction:` none, or one to three lines with the cause class and the cost.
- `Lesson:` none, or one proposed change and the sink it lands in.

A lesson that changes a rule or a doc is a proposal. It lands only after approval, in its own commit.

## End of the plan

Run V through the `xtask-verify` skill on the final head. Write the verdict lines in the impl file. Then write the PR description.
