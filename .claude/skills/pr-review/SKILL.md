---
name: pr-review
description: Review a pull request that carries out a plan from plans/, against the plan, its impl log, the repo rules and the design-review checklist, then post the review to the PR in STE. Start it by hand with a PR number.
disable-model-invocation: true
---

# pr-review

Input: a PR number. Optional: the plan and impl paths, and `dry-run`. Say what you understood as your input, in one line, before you start.

The user starts this skill by name. That authorizes posted reviews on the PR it names, including a further round on a head that already has one. It authorizes nothing else. The review event is always `COMMENT`. Never approve, request changes, resolve a thread or merge. Work inline. Do not start subagents.

## 1. Collect the context

1. Run `bash .claude/skills/pr-review/scripts/pr-context.sh <PR> target/pr-review/<PR>`. It prints the PR, its commits, its files, the plan and impl files, the PR body against the template, the CI runs and any earlier review. It writes the head SHA to the review directory. If the directory holds files for another head, the script moves it aside, so old findings never reach a new review.
2. If it prints `already reviewed`, read the earlier review and post only what it lacks.
3. Read the code at the head without a checkout: `git fetch origin <head ref>`, then `git show <sha>:<path>` and `git diff <merge-base>..<sha>`. For a fork PR, read the diff through the API.
4. Read the plan and the impl log in full. Read `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem the diff touches.

## 2. Audit

Record each check as passed, failed or not checked. Raise a finding only for a fact you confirmed in the code, the log or the diff.

1. **Plan conformance.** If `pr-context.sh` reports that the PR is not plan-driven, write "not checked: no plan" in the summary and go on. Otherwise run `bash .claude/skills/pr-review/scripts/plan-table.sh <plan file> <base ref> <head sha>`. It prints one row per plan step or milestone with the commits that name it and whether the impl log has a section for it, and it lists the commits that name no step. Fill the `<judge>` column: the evidence and the status of each row. A step with no commit, a commit with no step and a deviation that the impl log does not record are findings.
2. **Evidence.** A verdict belongs to the head it ran on. A claim names the check that pins it, and the check runs against the real entity. A fake host's canned answer is not evidence. Compare each verification line in the PR body and the impl log with the CI runs. Check that `Not verified` lists what was not run.
3. **Rules.**
   - Run `bash .claude/skills/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh <base>`. Each new `unsafe` token needs its reason in the impl log and in the PR body. A raised baseline needs a decision record in the same commit.
   - Added comments must follow the comment rule. `#[allow]` must not appear.
   - A change to `system` or `protocol/*` needs the maintainer's approval. Look for it.
   - Check the dependency arrows, the 486 floor, the 32-bit hazards and the mask-call allow-list in the diff.
   - New files in `docs/decisions/` and `docs/todo/` must follow their README format.
4. **Design.** Run `bash .claude/skills/design-review/scripts/docs-for.sh <base ref> <head sha>`. Apply the checklist sections and the architecture docs it lists to each boundary the diff touches. Check each stop-and-ask trigger it fires. Answer the seven review questions.
5. **PR body.** The Commits table must match the real commits. `Verification` must name exact commands and results. The benchmark rule needs its values, SHAs and any `WARNING:` line in both the impl log and the body.
6. **Follow-ups.** Work that the diff leaves out must have a `docs/todo/` file or a decision record.

## 3. Write the review

1. Write `summary.md` in the review directory. Follow `references/ste-comments.md`.
2. Write one file per finding: `01-<name>.md`, `02-<name>.md`. The first line is `<path>:<line>`, a line on the right side of the diff. The rest is the comment, in the shape that `references/ste-comments.md` gives.
3. Put a finding that has no changed line in `summary.md`, not in a comment file.
4. Order the findings by severity. Do not post a style preference as `Required.`

## 4. Post

1. Run `bash .claude/skills/pr-review/scripts/post-review.sh <PR> target/pr-review/<PR> --footer-file .claude/skills/pr-review/references/footer-claude-code.md`. In another harness, give that harness's footer file, or no footer. Add `--dry-run` when the user asks for it.
2. The script lints every comment against STE. On exit 1, rewrite the comments the script names and run it again.
3. Exit 3 means the PR head moved. Start again from step 1.
4. A comment on a line outside the diff moves into the summary. The script does this itself.
5. Report to the user: the PR URL, the number of findings by label, the checks that passed and the checks you did not run.
