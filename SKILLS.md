# RosX agent skills

Eleven skills turn the repeated procedures of this repository into short, loadable instructions. Most come with scripts, so the fixed steps run the same way every time. `AGENTS.md` holds the rules and the index. This file explains what each skill is for and how to use it.

## How to use a skill

- Skills live in `.claude/skills/<name>/`. Each has a `SKILL.md` and, where useful, `scripts/` and `references/`.
- Claude Code: type `/<name>`, or let the agent load the skill from its description.
- OpenCode: write `@<name>` in a prompt. The agent can also load a skill itself through the `skill` tool.
- `plan-feature`, `execute-plan`, `pr-review` and `pr-review-check` load only when you name them, because they commit, push or post to GitHub.
- Run a script from the repository root: `bash .claude/skills/<name>/scripts/<script>.sh`. A script that needs arguments prints its usage when you call it without them.
- Scripts target Linux with GNU tools. macOS is out of scope.

`cargo xtask check` guards the skills. `check-skills` checks the front matter, the scripts and references each `SKILL.md` names, the `AGENTS.md` Skills index and this file. `skill-smoke` runs the scripts on a fixture repository.

## At a glance

| Skill | Problem it solves | Start it |
|---|---|---|
| `plan-feature` | Each new feature needs the same plan, evidence log and plan PR | when you ask for a plan, as `@plan-feature <description>` |
| `execute-plan` | A fresh agent must take over a plan PR and run the plan to the end | when you ask to execute a plan PR, as `@execute-plan <PR>` |
| `xtask-verify` | A truncated log or a stale run gets cited as a passing suite | before `cargo xtask test` or `verify` |
| `qemu-integration-debugging` | A by-hand QEMU run fails or looks silent for a known reason | before a by-hand suite or boot |
| `record-unsafe-or-baseline-raise` | A new `unsafe`, comment or `#[allow]` trips the style gate | before you add one |
| `design-review` | A change breaks an invariant that sits in a doc nobody read | before a design change, and before commit |
| `new-plan-step` | Plan work drifts from the plan, or loses its evidence log | when you write, resume or finish a plan step |
| `retro` | The same friction repeats from step to step | at the end of every plan step |
| `pr-description` | A PR body disagrees with the real commits | when you write or refresh a PR body |
| `pr-review` | A plan-driven PR needs a consistent review | when you ask for a review |
| `pr-review-check` | A review needs fixes, replies and resolved inline threads | when you ask to address a review, as `@pr-review-check <PR>` |

## `plan-feature`

**Solves.** Every feature starts the same way: a discussion without code, then a plan and an empty evidence log, then a plan PR. The steps were typed out as a prompt each time.

**Use it when** you start a new feature or change: `@plan-feature <description>`. Starting it authorizes the plan commit, a push to the working branch and one plan PR, after you approve the plan in the conversation. It writes no code.

**How.**
1. Orient: `scripts/plan-branch.sh <slug>` keeps the session branch, or creates `plan-<slug>` from `origin/main`. The agent reads the docs `design-review` lists, the open decisions and the existing plans.
2. Discuss: the agent asks only the questions that change the plan and measures what it can.
3. Approval gate: one question, "approved? commit, push and open the PR?".
4. Write: `plans/<slug>.md` from the template and `plans/<slug>-impl.md` from `new-plan-step/scripts/new-impl.sh`. `scripts/plan-lint.sh plans/<slug>.md` checks the plan: required sections, a `Gate:` line per milestone, the base commit, an empty friction log, and no file outside `plans/` and `docs/`. Then `cargo xtask check`.
5. Commit, push and `scripts/open-plan-pr.sh "Plan <what it does>" <body-file>`. The title starts with `Plan `. The script checks the body and creates the PR through the REST API.

## `execute-plan`

**Solves.** A fresh agent with no context must take over a plan PR and carry it out the same way each time, with the same gates and evidence.

**Use it when** a plan PR exists and you want it built: `@execute-plan <PR>`. It commits and pushes to the PR branch and updates the PR body and title. It never merges.

**How.**
1. Take over: `new-plan-step/scripts/resume.sh <PR>`, then read the plan and the impl log.
2. `scripts/plan-status.sh plans/<slug>.md` prints the milestone table and the next step (`NEXT: M2`, `NEXT: V` or `NEXT: finish`). The commits, not the agent's memory, hold the state, so a new session can resume.
3. Per milestone: change, `design-review`, the gate through `xtask-verify`, `unsafe` records, the impl entry, one commit, `retro`.
4. Merge evidence: `suite.sh verify cargo xtask verify` runs the gate and integration on x86_64 and x86_64-mmu by default; `verify all` runs every port and the boot test. For the Podman environment, use `suite.sh verify-container bash xtask/container/run.sh cargo xtask verify`; `suite.sh` detects the wrapper and skips the host quiet wait. Record the verdict lines in the impl log. CI is the final gate.
5. Finish: `pr-description/scripts/update-pr.sh <PR> <body-file> --title "<result>"` drops the `Plan ` prefix and states what the PR now does.

## `xtask-verify`

**Solves.** Suite verdicts came from the tail of a log, from a run on an older commit, or from a run that contended with another QEMU suite. Each one produced a false pass or a wasted rerun.

**Use it when** you run `cargo xtask test` or `verify`, cite a suite result as evidence, or an integration case fails.

**How.**
- `scripts/suite.sh <name> cargo xtask verify` waits for a quiet host, runs the suite and prints the verdict. Add `--no-quiet` for `cargo xtask check`. For a container run, use `suite.sh <name> bash xtask/container/run.sh cargo xtask verify`; automatic wrapper detection skips the quiet wait, while host runs keep it.
- The verdict is `PASS`, `FAIL`, `INCOMPLETE` or `NEVER-RAN`, with `STALE-HEAD` and `DIRTY-TREE` notes. The exit code carries it.
- `scripts/verdict.sh <name>` reads an earlier verdict. `scripts/quiet-host.sh` checks the host alone.
- `scripts/rerun-failed.sh <name> --arch <x86_64|x86_64-mmu|x86_32> [--suite <target>] [--container]` reruns the one failed test target once. Only a second failure is real. `--container` reads the host suite log but uses `target-container` artifacts through the wrapper.

## `qemu-integration-debugging`

**Solves.** The harness has traps that cost whole sessions: a relative `ROSX_KERNEL_ELF`, a wrong kernel path for x86_32, a monitor that swallows the debug stream and makes a healthy boot look silent.

**Use it when** you run the integration suites by hand, boot QEMU by hand, or an x86_32 run fails at once.

**How.** `scripts/by-hand-env.sh <x86_64|x86_64-mmu|x86_32> [release|debug] [target-root]` prints `ROSX_ARCH` and the absolute `ROSX_KERNEL_ELF`, and names each missing boot file with the command that builds it. Pass an absolute `target-container` root for wrapper-built artifacts. The skill lists the required QEMU flags, the flaky rows and the CI checks that mislead.

## `record-unsafe-or-baseline-raise`

**Solves.** `check-style` counts `unsafe`, comments and `#[allow]` against a baseline. Each rule has an exact way out, and getting it wrong wastes gate runs.

**Use it when** you add or remove an `unsafe` token, a comment, a doc comment on an unsafe item or a lint attribute, or the gate reports a baseline change.

**How.**
- `scripts/new-unsafe.sh --block` prints one bullet per added `unsafe` line, to paste into the impl file and the PR body.
- `scripts/new-unsafe.sh --check <impl-file>` fails when a file with new `unsafe` is not named there.
- `cargo xtask check-style --update-baseline --allow-increase "<reason>"` raises the `unsafe` baseline and writes the decision record. The skill gives the full steps.

## `design-review`

**Solves.** The invariants of a subsystem live in `docs/architecture/`. An agent that does not know which doc applies breaks one.

**Use it when** you change a subsystem, a trait boundary, a crate dependency or a wire format, and again before you commit.

**How.** `scripts/docs-for.sh [base] [head]` maps the changed paths to the architecture docs and the checklist sections that apply. It also fires the stop-and-ask triggers: an ABI or wire change, a new third-party crate or a wider 486 floor. The skill lists the seven review questions to answer in the impl file.

## `new-plan-step`

**Solves.** Plan work needs one layout: a plan, an evidence log, one gated commit per step, and a rule for benchmarks.

**Use it when** you write a plan, start or resume plan work, finish a step or run a benchmark.

**How.**
- `scripts/resume.sh <PR|branch>` checks out the branch, refuses a dirty tree, lists the plan files and runs `docs-for.sh`.
- `scripts/new-impl.sh <slug> "<Title>"` creates the impl file from its template.
- `references/` holds the plan and impl templates. The skill covers the commit and push rules.

## `retro`

**Solves.** Friction repeats because nobody records it in a form a script can count.

**Use it when** a plan step ends, and when you ask for a retro review.

**How.**
- `scripts/signals.sh` prints the step's signals before you judge it.
- `scripts/friction.sh <slug> "<step>" "<event>" <CAUSE-CLASS> "<cost>"` appends a validated line to the friction log.
- `scripts/recurrence.sh <CAUSE-CLASS> [keyword]` counts the plans that share a cause. A process rule needs two.
- A lesson that changes a rule is a proposal. It lands only after approval, in its own commit.

## `pr-description`

**Solves.** PR bodies that omit commits, cite a SHA the branch does not hold, or leave a placeholder. `gh pr edit` also fails on this repository.

**Use it when** you write a PR body, after you push more commits, and before you end a session that changed a PR branch.

**How.**
- `scripts/body-skeleton.sh > body.md` fills the template sections, the Commits table, the new `unsafe` lines and the latest suite verdicts.
- `scripts/check-body.sh body.md` finds missing sections, placeholders, omitted commits, unreachable SHAs and a vague Verification.
- `scripts/update-pr.sh <PR> body.md` runs the check and updates the PR through `gh api`.

## `pr-review`

**Solves.** A plan-driven PR needs the same checks each time: plan conformance, evidence, repo rules, design, the PR body. The comments must follow ASD-STE100.

**Use it when** you ask for a review of a PR, as `@pr-review <PR>` or `/pr-review <PR>`. It posts one review with event `COMMENT`. It never approves, requests changes or merges.

**How.**
1. `scripts/pr-context.sh <PR> target/pr-review/<PR>` collects the PR facts, the plan files and the CI runs.
2. `scripts/plan-table.sh <plan> <base> <head>` builds the plan-conformance table.
3. The agent reads the diff, runs `design-review` and writes `summary.md` and one `NN-name.md` file per finding.
4. `scripts/post-review.sh <PR> <dir> --footer-file .claude/skills/pr-review/references/footer-claude-code.md` lints the comments against STE and posts the review. Add `--dry-run` to preview.
5. Exit codes: 1 STE lint failed, 2 bad format, 3 the PR head moved, 4 this head already has a review.

## `pr-review-check`

**Solves.** A `pr-review` review needs a repeatable path from its comments to fixes, verification, PR updates and resolved inline threads.

**Use it when** you ask to address a review, as `@pr-review-check <PR>`. Explicit invocation authorizes commits and pushes to that PR branch, PR-body updates, short replies to inline comments and resolution of their review threads. It never merges or approves. Summary-level findings get a consolidated PR comment because they have no review thread to resolve.

**How.**
1. `new-plan-step/scripts/resume.sh <PR>` checks out the branch and refuses a dirty tree.
2. `pr-review-check/scripts/review-context.sh <PR> target/pr-review-check/<PR>` selects the latest current-head `pr-review` review, or resumes the saved review after a push. Add `--review <id>` to select an earlier round explicitly.
3. The agent lists each unresolved comment, fixes or explains it, records the outcome, runs the gates and commits related fixes together. Unrelated fixes get separate commits.
4. The agent writes `replies/<comment-id>.md` and, when needed, `summary-reply.md`.
5. `pr-review-check/scripts/finish-review.sh <PR> <dir> <pushed-head>` verifies the head, posts marked replies, resolves inline threads through GraphQL and posts the summary reply. Add `--dry-run` to preview.
6. A later run skips marked replies and resolved threads. It never touches human comments or another review.

## Adding or changing a skill

- Create `.claude/skills/<name>/SKILL.md` with front matter `name` (same as the directory) and `description`.
- Add the skill to the `AGENTS.md` Skills index and to this file. `cargo xtask check-skills` fails when any of the three disagree.
- Put a fixed command sequence in a script and add a case to `xtask/skill-smoke.sh`. Keep judgment in the prose.
