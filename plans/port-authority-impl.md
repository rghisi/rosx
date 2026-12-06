# Port authority — implementation evidence log

Parent document: `plans/port-authority.md`. Base: `main@bd0a67a`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D6 here with its reason)

## Milestones

### M0 — pin the behaviour

(`rg` results; how `handle_syscall` builds hosts; tests that pin each behaviour)

### M1 — move the grant policy and switch every user

### M2 — new tests and parallel safety

(`--test-threads=4` result)

### M3 — documentation

### V — merge evidence

(`cargo xtask verify` command, head SHA, exit code, log path, start/end stamps, stage list, per-arch results; boot-log port acquisitions before and after)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
