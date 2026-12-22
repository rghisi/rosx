---
status: open
date: 2026-12-20
revisit-when: PR #238 changes the service names
---

## Question
Should a check pin the probe literals in the per-port `init.cfg` files to the protocol crates' constants?

## Chosen
No check. The maintainer decided the writer of each config file owns their probe strings' correctness. The files live under `arch/<family>/<platform>/src/` and `cargo xtask build` packs them into the ROM as-is; a probe typo shows up at boot as `[INIT] <probe> not ready` after the ~10 s probe budget, with the plan continuing to the next step and ultimately to a shell (log-and-continue).

## Alternatives
A build-time or unit check comparing each `service` line's probe against `wire::SERVICE_NAME`/`SOURCE_NAME_*` (rejected: it would give `xtask` or a test crate an arrow to every protocol crate just to read six strings, and the config format has no place for a constant reference); an `init` runtime fallback to a built-in probe table (rejected: the literals would then exist twice, and the table is exactly the kind of duplicated domain knowledge the design principles push out of shared crates).

## Consequences
A renamed service that misses its config update boots to a shell with one `<probe> not ready` line instead of failing the build. The service-name mechanism is expected to change with PR #238 (class-based IPC names, `plans/ipc-service-classes.md`), which will touch these literals anyway; when it lands, the revisit trigger fires and the pinning question is decided once, against the new naming.
