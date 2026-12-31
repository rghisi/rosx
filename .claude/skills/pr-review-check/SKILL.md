---
name: pr-review-check
description: Address the comments from a pr-review review of a pull request, then commit, push, update the PR, reply to inline comments and resolve their review threads. Start it by hand with a PR number.
disable-model-invocation: true
---

# pr-review-check

Input: a PR number. Optional: a review id and `dry-run`. Say what you understood as your input, in one line, before you start. With `dry-run`, do not edit the PR branch; collect context and show the proposed dispositions. Reply files may be written only under `target/`.

The user starts this skill by name. That authorizes commits and pushes to the named PR branch, updates to its PR body, replies to inline comments from the selected `pr-review` review, resolution of their review threads, and one consolidated PR comment for summary-level findings. It authorizes nothing else. Never merge, approve, request changes, push to another branch, or resolve a human review or a review other than the selected one. Do not start subagents.

## 1. Collect the context

1. Run `bash .claude/skills/new-plan-step/scripts/resume.sh <PR>`. It checks out the PR branch, refuses a dirty tree and lists the plan files and docs that apply. Read the plan and impl log in full when they exist.
2. Run `bash .claude/skills/pr-review-check/scripts/review-context.sh <PR> target/pr-review-check/<PR>`. Add `--review <review-id>` when you are resuming an earlier review after pushing fixes. The script writes the selected review, its inline comments, its GraphQL threads and any summary findings under the context directory.
3. Read `context.json`, `inline.json` and `summary-findings.md`. If the selected review names an older head, stop and ask before editing unless you are resuming your own pushed fix round with the same context directory and review id.
4. Skip resolved threads and threads whose body already contains `pr-review-check-reply`. Revalidate an outdated thread against the current code before you resolve it.

## 2. Present and fix

1. List each unresolved inline comment with its id, path, line and body. List summary findings separately. Ask a question when the comment asks one; do not guess an answer.
2. Fix each comment or record a reasoned disagreement. Do not widen the scope of a review fix. Related fixes share one commit; unrelated fixes get separate commits.
3. Record each comment and its outcome in the impl log when the PR has one. Run `design-review` before each commit, record any new `unsafe` tokens, and run the gate through `xtask-verify`. Never skip or loosen a gate.
4. Commit the fixes. Before every push, compare the PR head with the expected head and stop if it moved. Push only the named PR branch.
5. Refresh the PR body with `pr-description`, including the real commits and the exact verification results.

## 3. Reply and resolve

1. For every unresolved inline comment, write `replies/<comment-id>.md` in the context directory. Keep the reply short. Name the commit and the check that proves the fix, or explain the disagreement. Do not add the marker; the script adds it.
2. If summary findings are present and unanswered, write `summary-reply.md` with the consolidated response. Summary findings have no review thread and cannot be resolved.
3. Immediately before running `finish-review.sh`, re-run `review-context.sh` with the same context directory and `--review <selected-review-id>` so the final actions use current thread state. If a thread gained a new human comment, stop and ask.
4. Run `bash .claude/skills/pr-review-check/scripts/finish-review.sh <PR> target/pr-review-check/<PR> <pushed-head>`. Add `--dry-run` to preview without posting or resolving. The script verifies the pushed head, posts replies with markers, resolves inline threads through GraphQL and posts the summary reply when needed.
5. If an action fails, stop and report it. A later run with the same context directory and review id skips replies whose markers already exist and finishes the remaining resolution.

## Rules

- Work only on unresolved inline comments from the selected `pr-review` review.
- Never reply to or resolve a comment from another review or from a human reviewer.
- Do not claim that a summary finding was resolved.
- Do not merge or approve the PR.
- Report the PR URL, the commits, the checks run and any comment that still needs a decision.
