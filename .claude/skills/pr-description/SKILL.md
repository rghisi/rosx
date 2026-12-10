---
name: pr-description
description: Write or refresh the description of a pull request from the repo template, check it against the real commits, and update it through the REST API. Use when you write a PR body, after you push more commits to a PR, and before you end a session that changed a PR branch.
---

# pr-description

The PR template is `.github/pull_request_template.md`. Creating a PR stays a manual act that the user requests. This skill writes and updates the description of a PR that exists.

## Write the body

1. Run `bash .claude/skills/pr-description/scripts/body-skeleton.sh [base] > <body-file>`. The base defaults to `main`. The skeleton has the template sections, the Commits table from `git log`, the new `unsafe` lines and the latest verdict lines of `target/suite-logs/`.
2. Replace each `<...>` placeholder. Keep the section order.
   - `What this is`: the plan or goal in one or two sentences. Name the plan file when there is one.
   - `Semantics`: what the diff does not show. Name each decision record and todo file.
   - `Verification`: exact commands and results, and the head SHA each result belongs to. Take them from the `xtask-verify` verdict. Do not write "tests pass".
   - `Not verified`: what you did not run and what the environment cannot show. State it plainly.
   - `Out of scope`: what the PR leaves unbuilt, and where the follow-up is tracked.
3. Record each new `unsafe` token with its reason. Record each benchmark with its values, the commit SHA of each tree, the percent difference and any `WARNING: threshold exceeded` line. See `record-unsafe-or-baseline-raise` and `new-plan-step`.
4. Delete `Where reality differed from the plan` when nothing differed. Fill it when the work contradicted the plan or the docs.
5. End the body with the attribution lines that your harness gives you. Do not write them from memory.

## Check and update

1. Run `bash .claude/skills/pr-description/scripts/check-body.sh <body-file> [base]`. It fails on a missing section, a left-over placeholder, a commit that the body omits, a commit that HEAD cannot reach, a vague `Verification` and an `unsafe` line the body does not mention.
2. Run `bash .claude/skills/pr-description/scripts/update-pr.sh <PR> <body-file> [base] [--title "<title>"]`. It runs the check again and then updates the PR with `gh api -X PATCH` and `-F body=@<file>`. `--title` also sets the PR title, for example to drop the `Plan ` prefix when the plan is done.
3. Do the check again after each push to the PR. The Commits table drifts with every new commit.

## Why the script uses the REST call

- `gh pr edit` fails on this repository with a Projects (classic) GraphQL error.
- In `gh api`, `-F` reads `body=@<file>`. `-f` posts the text `@<file>` as the body. Use `-F` for every body, including thread replies.
