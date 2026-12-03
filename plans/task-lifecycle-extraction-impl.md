# Task lifecycle extraction — implementation evidence log

Parent document: `plans/task-lifecycle-extraction.md`. Base: `main@ded79bd`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D5 here with its reason)

## Milestones

### M0 — characterisation tests

(existing tests that already pin each of the five teardown steps; tests added; gate output)

### M1 + M2 — lifecycle, adapters, switch-over

(single commit or two, and why; gate output; `unsafe` baseline before and after)

### M3 — documentation

(files updated; grep result for the old names)

### V — merge evidence

(`cargo xtask verify` command, exit code, log path, stage list, per-arch suite results)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
