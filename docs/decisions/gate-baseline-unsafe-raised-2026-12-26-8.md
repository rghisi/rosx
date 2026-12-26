---
status: decided
date: 2026-12-26
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
tests-integration/src/qemu.rs set_psx_session_port sets ROSX_PCSX_SIO1_PORT through std::env::set_var, whose only edition-2024 form is unsafe; the harness is single-threaded at this call site (it runs before the session spawns) and the psx runner reads the value in the same process.

- tests-integration: 5 -> 6

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
