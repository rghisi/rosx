# Group memory port — implementation evidence log

Parent document: `plans/group-memory-port.md`. Base: `main@0b19db8`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D8 here with its reason)

## Milestones

### M0 — pin the behaviour

(tests that already pin each behaviour; byte-pin test; how `check-style` counts `unsafe`; `rg` results for `elf_arch` and `FunctionTask`)

### M1 — pure program plan and safe install

(`unsafe` before and after)

### M2 — the port and the fake

(callers migrated; `bench_allocator` numbers before and after)

### M3 — thread the port

(tests moved to the fake; arch call sites changed)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, head SHA, exit code, log path, stage list, per-arch results; `bench_allocator` before and after; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
