---
status: open
date: 2026-12-19
revisit-when: an x86 serial console ships as a product feature
---

## Question

Should the x86 test console move from debugcon output plus monitor `sendkey` to a UART?

## Chosen

No — x86 keeps debugcon out and PS/2 keystrokes through the QEMU monitor (decision D4 of
`plans/harness-console-channels.md`, taken under the autonomy rules). The console seams make a
later move an additive change, not a rewrite.

## Alternatives

Moving x86 to the UART console now (one console implementation for every arch, but it would
need an x86 UART driver and a serial input daemon in the product first, with no product
feature asking for them); a hybrid debugcon-out/UART-in pairing (needs a Unix-socket chardev
for the input leg; designed only as far as the precondition note in Design 3.5).

## Consequences

The PS/2 path keeps its only integration coverage. When the revisit trigger fires — a real
serial-console feature on x86 — moving the tests to a UART would drop that coverage unless a
dedicated keyboard test set is kept; the move then needs that set as part of its scope.
