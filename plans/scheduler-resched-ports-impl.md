# Scheduler and resched ports — implementation evidence log

Parent document: `plans/scheduler-resched-ports.md`. Base: `main@bd0a67a`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D8 here with its reason)

## Milestones

### M0 — pin the behaviour

(`ExecutionState` offset check for both arches; `rg` results; tests that pin the resched order and the preemption restore)

### M1 — the adapters move

### M2 — the factory takes ports

### M3 — the resched port

### M4 — the no-preempt helper

(remaining `preemption_enabled = ` sites with reasons)

### M5 — documentation

### V — merge evidence

(`cargo xtask verify` command, head SHA, exit code, log path, start/end stamps, stage list, per-arch results; `ipc_wake_latency` before and after; `rg switch_to_scheduler kernel` before and after; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
