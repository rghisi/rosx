# <Title> — <one-line goal>

> **Status:** planned (<date>). Written against `main@<sha>`. Nothing in this plan is built yet.
> **Origin:** why this work exists: the survey, the review or the issue that started it.
> **Evidence base:** the files, commands and docs you read to write the plan.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

What changes, in two or three lettered points (A, B, C). Then one sentence on what does not change: ABI, `system/`, `protocol/*`, new `unsafe`, 486 floor.

## Today

What the code does now, with file paths. Mark every claim you did not verify as **Unverified:** and give the command that settles it at M0.

## Design

The shapes, signatures and boundaries. Name the invariant or the principle each choice follows. Put a choice that can wait in `docs/decisions/` and name the default.

## Milestones

### M0 — pin the behaviour
Characterisation tests that pass on the unchanged code. They settle every **Unverified:** claim.
Gate: the commands and their expected output.

### M1 ... Mn — one reviewable step each
Files to change, the exact change and why. Each step leaves `cargo xtask check` green.
Gate: the commands and their expected output.

### V — merge evidence
Run the default `cargo xtask verify` through the `xtask-verify` skill on the final head, plus the ports required by the skill's "When to add a port" table for this plan's changes. Record the scope and anything left to CI.

## Out of scope

What this plan leaves unbuilt, and the `docs/todo/` file that tracks it.
