---
name: plan-feature
description: Start the plan for a new feature or change. Discuss the plan without code, write the plan and its empty evidence log, then commit, push and open the plan PR. Start it by hand with a feature description.
disable-model-invocation: true
---

# plan-feature

Input: a description of the feature or change. Say what you understood as your input, in one line, before you start.

The user starts this skill by name. That authorizes the plan commit, a push to the working branch and one plan PR, after the approval in step 3. It authorizes no code and no merge. A plan PR carries only files under `plans/` and `docs/`.

Another agent executes the plan later with the `execute-plan` skill, with no other context. Write for that reader.

## 1. Orient

1. Run `bash .claude/skills/plan-feature/scripts/plan-branch.sh <slug>`. The slug is the feature name in lower-case kebab-case, for example `port-authority`. The script keeps the branch your session already works on. It creates `plan-<slug>` from `origin/main` when you are on `main`.
2. Run `bash .claude/skills/design-review/scripts/docs-for.sh` with the paths you expect to change in mind. Read the architecture docs and checklist sections it lists, and the invariants at the top of each. Read `docs/architecture/design-review-checklist.md`.
3. Run `cargo xtask decisions`. Read each open decision and `docs/todo/` file that touches the feature. List `plans/` for a plan on the same topic. If one exists, tell the user before you go on.
4. Read the code the feature touches. A claim you did not check is **Unverified:** in the plan.

## 2. Discuss, without code

1. Put the goal, the design options and your recommendation to the user. Give a recommendation, not a survey.
2. Ask only the questions that change the plan. A choice that can wait becomes a `docs/decisions/` record with a named default.
3. Measure what you can now: a benchmark baseline, a size, a call-site count. A number in the plan comes from a command you ran.
4. Stop and ask before you plan any of these: a broken invariant or architecture principle, a new third-party dependency, an ABI or wire change in `system` or `protocol/*`, a wider 486 floor, a claim that needs hardware evidence.
5. Write no code and no plan file until the user answers.

## 3. Approval gate

Summarize the plan in a few lines: goal, milestones, out of scope, open risks. Ask once: "Is this plan approved? Commit, push and open the plan PR?" Go on only after a clear yes. A change request sends you back to step 2.

## 4. Write the plan

1. Copy the layout of `.claude/skills/new-plan-step/references/plan-template.md` to `plans/<slug>.md`. Write the base commit as `main@<sha>`.
2. Start with M0: characterisation tests that pass on the unchanged code. Give every milestone a `Gate:` line with its commands. End with V: the merge evidence.
3. Create the evidence log: `bash .claude/skills/new-plan-step/scripts/new-impl.sh <slug> "<Title>"`. Leave its friction log empty.
4. Record each decision that can wait in `docs/decisions/` and each out-of-scope item in `docs/todo/`, as `AGENTS.md` says.
5. Run `bash .claude/skills/plan-feature/scripts/plan-lint.sh plans/<slug>.md`. Fix each problem it prints.
6. Run `cargo xtask check` through the `xtask-verify` skill. Fix a failure at its cause.

## 5. Commit, push and open the PR

1. Commit the plan, the evidence log and any decision or todo files. Use no message prefix — the plan's step-name prefix belongs to the step commits, not to the plan-creating commit — and a short imperative subject. End the message with the attribution lines your harness requires. Push to the working branch.
2. Write the PR body with `bash .claude/skills/pr-description/scripts/body-skeleton.sh > <body-file>`. Fill each placeholder:
   - What this is: the feature and the plan file.
   - Commits: `plan commit` and "Adds the plan and the empty evidence log. No code yet."
   - Verification: the exact gate command and its result.
   - Not verified: everything. Nothing is built.
3. Run `bash .claude/skills/plan-feature/scripts/open-plan-pr.sh "Plan <what the plan does>" <body-file>`. The title starts with `Plan `. The script checks the body, refuses an unpushed branch or an existing PR, and creates the PR through the REST API.
4. Report to the user: the PR URL, the plan and evidence log paths, the milestones, and the open questions. Ask whether to watch the PR.

## Rules

- Do not write code in a plan PR. `plan-lint.sh` fails when a changed file is outside `plans/` and `docs/`.
- Do not mark a claim as verified when you did not run the command.
- Do not start the work. The `execute-plan` skill does that, in a new session.
