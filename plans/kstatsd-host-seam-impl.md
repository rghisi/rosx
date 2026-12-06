# Kstatsd host seam — implementation evidence log

Parent document: `plans/kstatsd-host-seam.md`. Base: `main@bd0a67a`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D6 here with its reason)

## Milestones

### M0 — pin the behaviour

(callers of `deliver_irq_event` and `deliver_to_service`; whether part B lands; tests that pin today's behaviour)

### M1 — `KstatsHost` and `serve_one`

### M2 — IPC manager tests on fakes

(`services()` calls remaining in `ipc/*.rs` tests, with reasons)

### M3 — IRQ delivery port (conditional)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, head SHA, exit code, log path, start/end stamps, stage list, per-arch results)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
