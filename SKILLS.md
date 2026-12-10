# RosX agent skills

Eight skills turn the repeated procedures of this repository into short, loadable instructions. Most come with scripts, so the fixed steps run the same way every time. `AGENTS.md` holds the rules and the index. This file explains what each skill is for and how to use it.

## How to use a skill

- Skills live in `.claude/skills/<name>/`. Each has a `SKILL.md` and, where useful, `scripts/` and `references/`.
- Claude Code: type `/<name>`, or let the agent load the skill from its description.
- OpenCode: write `@<name>` in a prompt. The agent can also load a skill itself through the `skill` tool.
- `pr-review` loads only when you name it, because it posts to GitHub.
- Run a script from the repository root: `bash .claude/skills/<name>/scripts/<script>.sh`. A script that needs arguments prints its usage when you call it without them.
- Scripts target Linux with GNU tools. macOS is out of scope.

`cargo xtask check` guards the skills. `check-skills` checks the front matter, the scripts and references each `SKILL.md` names, the `AGENTS.md` Skills index and this file. `skill-smoke` runs the scripts on a fixture repository.

## At a glance

| Skill | Problem it solves | Start it |
|---|---|---|
| `xtask-verify` | A truncated log or a stale run gets cited as a passing suite | before `cargo xtask test` or `verify` |
| `qemu-integration-debugging` | A by-hand QEMU run fails or looks silent for a known reason | before a by-hand suite or boot |
| `record-unsafe-or-baseline-raise` | A new `unsafe`, comment or `#[allow]` trips the style gate | before you add one |
| `design-review` | A change breaks an invariant that sits in a doc nobody read | before a design change, and before commit |
| `new-plan-step` | Plan work drifts from the plan, or loses its evidence log | when you write, resume or finish a plan step |
| `retro` | The same friction repeats from step to step | at the end of every plan step |
| `pr-description` | A PR body disagrees with the real commits | when you write or refresh a PR body |
| `pr-review` | A plan-driven PR needs a consistent review | when you ask for a review |

## `xtask-verify`

**Solves.** Suite verdicts came from the tail of a log, from a run on an older commit, or from a run that contended with another QEMU suite. Each one produced a false pass or a wasted rerun.

**Use it when** you run `cargo xtask test` or `verify`, cite a suite result as evidence, or an integration case fails.

**How.**
- `scripts/suite.sh <name> cargo xtask verify` waits for a quiet host, runs the suite and prints the verdict. Add `--no-quiet` for `cargo xtask check`.
- The verdict is `PASS`, `FAIL`, `INCOMPLETE` or `NEVER-RAN`, with `STALE-HEAD` and `DIRTY-TREE` notes. The exit code carries it.
- `scripts/verdict.sh <name>` reads an earlier verdict. `scripts/quiet-host.sh` checks the host alone.
- `scripts/rerun-failed.sh <name> --arch <x86_64|x86_32>` reruns the one failed test target once. Only a second failure is real.

## `qemu-integration-debugging`

**Solves.** The harness has traps that cost whole sessions: a relative `ROSX_KERNEL_ELF`, a wrong kernel path for x86_32, a monitor that swallows the debug stream and makes a healthy boot look silent.

**Use it when** you run the integration suites by hand, boot QEMU by hand, or an x86_32 run fails at once.

**How.** `scripts/by-hand-env.sh <x86_64|x86_32>` prints `ROSX_ARCH` and the absolute `ROSX_KERNEL_ELF`, and names each missing boot file with the command that builds it. The skill lists the required QEMU flags, the flaky rows and the CI checks that mislead.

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

## Adding or changing a skill

- Create `.claude/skills/<name>/SKILL.md` with front matter `name` (same as the directory) and `description`.
- Add the skill to the `AGENTS.md` Skills index and to this file. `cargo xtask check-skills` fails when any of the three disagree.
- Put a fixed command sequence in a script and add a case to `xtask/skill-smoke.sh`. Keep judgment in the prose.
