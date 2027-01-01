---
name: execute-plan
description: Take over a plan PR and execute the plan in it, milestone by milestone, with the repo's gates and evidence rules. Start it by hand with a PR number.
disable-model-invocation: true
---

# execute-plan

Input: the number of a PR that carries `plans/<slug>.md` and `plans/<slug>-impl.md`. Say what you understood as your input, in one line, before you start.

The user starts this skill by name. That authorizes commits and pushes to the PR branch, and updates to the PR body and title. It authorizes no merge, no approval and no push to another branch.

You may have no other context. The plan, the impl log and the commit history hold the state. A milestone is done when its commit and its impl entry exist.

## 1. Take over

1. Run `bash .claude/skills/new-plan-step/scripts/resume.sh <PR>`. It checks out the PR branch, refuses a dirty tree and lists the plan files and the docs that apply. Read the plan only after it ran.
2. Read the plan and the impl log in full. Read `docs/architecture/design-review-checklist.md` and each architecture doc the script lists.
3. Run `bash .claude/skills/execute-plan/scripts/plan-status.sh plans/<slug>.md`. The last line names the next milestone.
4. Stop and ask the user before you go on if the plan needs any of these: a broken invariant or architecture principle, a new third-party dependency, an ABI or wire change in `system` or `protocol/*`, a wider 486 floor, a claim that needs hardware evidence, deleting user data or history.

## 2. One milestone at a time

Repeat for the milestone that `plan-status.sh` names, in plan order. M0 comes first. It settles every **Unverified:** claim. Change the plan, with the user's approval, when M0 contradicts it.

1. Make the change that the plan gives. Write each deviation and each open choice in the impl log under `Decisions taken`, with the reason. A choice that can wait becomes a `docs/decisions/` record. Out-of-scope work becomes a `docs/todo/` file.
2. Change a document in the same commit as the code that makes its claim false.
3. Run `bash .claude/skills/design-review/scripts/docs-for.sh` again before you commit. Apply what it lists.
4. Record each new `unsafe` token as the `record-unsafe-or-baseline-raise` skill says: `new-unsafe.sh --block`, then `--check <impl-file>`.
5. Run the gate through `xtask-verify`: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet <name> cargo xtask check`. Run the plan's `Gate:` commands too. Fix a failure at its cause. Never skip, loosen or quarantine a gate.
6. Write the milestone in the impl log: the edits, the exact command, the result and what it proves. Record a benchmark as `new-plan-step` says.
7. Commit with a short imperative subject that names the plan's step: `plan-table.sh` matches step tokens in the commit subject only, so a step named only in the body counts for no step and `plan-status.sh` then reports the milestone as next. The step-name prefix (`M1: pin the behaviour`) is the permitted form; the no-message-prefix rule forbids other prefixes such as `fix:`. The body says why. End the message with the attribution lines your harness requires. Push to the PR branch. Write the commit SHA in the impl log in the next commit.
8. Load `retro` and run its step-end mode. Record each friction event with `friction.sh`. Report `Friction:` and `Lesson:` with the commit. A lesson that changes a rule or a doc is a proposal. It lands only after approval, in its own commit.
9. Run `plan-status.sh` again.

## 3. Merge evidence

1. When `plan-status.sh` says `NEXT: V`, run `bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify` with the default selection plus every port required by the `xtask-verify` skill's "When to add a port" table for this PR's changes. Start it in the background when your harness times out foreground calls.
2. Read the verdict. `PASS` with no `STALE-HEAD` and no `DIRTY-TREE` is evidence. Handle a failure as the `xtask-verify` skill says.
3. Write the verdict lines in the V section of the impl log. Commit and push. The verdict belongs to the head it ran on. A docs-only commit after it needs a note that says so.

## 4. Finish

1. Write the PR body: `bash .claude/skills/pr-description/scripts/body-skeleton.sh > <body-file>`, then fill each placeholder. Fill `Where reality differed from the plan` with every deviation.
2. Run `bash .claude/skills/pr-description/scripts/update-pr.sh <PR> <body-file> --title "<what the PR now does>"`. The title drops the `Plan ` prefix and states the result.
3. Report to the user: the PR URL, the verdict lines, the deviations, the friction and the lessons, and what you did not run. Ask whether to watch the PR.

## Rules

- Do not merge, approve or resolve a thread of someone else, except through an explicit `pr-review-check` invocation for that PR.
- Do not start a second milestone before the first has its commit and its impl entry.
- A review comment on the PR is a new round of work. Record it in the impl log and apply the same rules.
