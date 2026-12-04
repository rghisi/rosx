# Syscall host seam — implementation evidence log

Parent document: `plans/syscall-host-seam.md`. Base: `main@08ff6c7`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D6 here with its reason)

## Milestones

### M0 — what blocks the syscall file under test

(every compile error after removing the `cfg(not(test))` attributes; why `port_io` and `port_pool` are `cfg(not(test))`; characterisation tests added)

### M1 — futures report their own result

### M2 — the `UserMemory` port

(`unsafe` baseline before and after)

### M3 — domain split

(one entry per domain commit: tests added, gate output)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, exit code, log path, stage list, per-arch results; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
