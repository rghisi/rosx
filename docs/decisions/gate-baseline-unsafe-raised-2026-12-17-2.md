---
status: decided
date: 2026-12-17
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
xtask bench_ab installs a SIGINT forwarder so Ctrl-C kills each detached bench round's process group instead of orphaning its QEMU: forward_sigint_to_live_rounds (unsafe extern C signal handler, only killpg/atomic loads/raise inside, then SIG_DFL + raise) and install_sigint_forwarder cast the handler to libc's usize sighandler_t; rationale docs/rationale/bench-ab-sibling-kill.md

- xtask: 1 -> 5

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
