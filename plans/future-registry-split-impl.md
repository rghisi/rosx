# Future registry split — implementation evidence log

Parent document: `plans/future-registry-split.md`. Base: `main@ba1f46c`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

## Decisions taken

(none yet; record each deviation from the plan's decisions D1-D7 here with its reason)

## Milestones

### M0 — pin the behaviour

(grep results for the unverified claims; existing tests per pinned behaviour; tests added)

### M1 — waitset graph

(tests moved to the graph module; gate output)

### M2 — narrow ports

(call sites rewired; tests added; gate output)

### M3 — test-only surface

(`services()` calls remaining in `future/mod.rs` tests, with reasons; baseline changes)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, exit code, log path, stage list, per-arch results; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
