# Unified I/O windows — implementation evidence log

Parent document: `plans/unified-io-windows.md`. Base: `main@63ca205`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- 2026-12-20: the maintainer approved the M3 wire values: `IoAcquire = 48`, `IoRelease = 49` (38/39/46/47 retired), `IoSpace` as `Port = 0` and `Memory = 1`, and the out-struct `#[repr(C)] IoGrant { base: usize, space: usize }`. The five `Io*` error code values stay open until M3 and are confirmed then.

## Milestones

### M0 — pin the behaviour

Edits, then the gate: the exact command, the result and what it proves.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
