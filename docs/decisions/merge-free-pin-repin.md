---
status: decided
date: 2026-12-22
revisit-when: the app set changes enough to move either number again, or a pin starts failing on growth that is not legitimate
---

## Question

The kernel-pipes merge into main moves the `rom_release` free pins on two arches: the merged tree measures free 127775 KiB on x86_64 (pin 127848) and 253426 KiB on riscv64 (pin 255379). Regression, or stale baselines?

## Chosen

Stale baselines. The merged app set is the union of both sides — main added the `ipc` app with its class-based registry, the branch added `cat` and `wc` plus the larger stdio and pipeline core, and every app relinked against the merged usrlib. The release invariant was verified on the merged tree before re-pinning: one release per boot (832 KiB x86_64, 3420 KiB riscv64), the held ROM back on the heap, no `BAD-FREE`, no `[IRQGUARD]`. Re-pinned to the measured reality: x86_64 127848 → 127775, riscv64 255379 → 253426. The x86_32 pin (128134) and the `ps_listing` vfsd cap (6144) were re-measured on the merged tree and still hold — untouched. This is the revisit trigger `vfsd-cap-and-free-pin-raise.md` predicted.

## Alternatives

Treat the failures as a regression and shrink the app set — rejected: the growth is the union of two legitimate feature sets, and the release numbers prove the invariant itself is intact. Raise `FREE_SLACK_KIB` — rejected: the slack covers boot-to-boot noise, not 73 KiB (x86_64) and 280 KiB (riscv64) of app-set growth against the nearer pin.

## Consequences

The pins ratchet again: a future app-set change that moves either number re-pins it with a decision record in the same commit. A missing ROM release still leaves free a full ROM lower, far below both pins.
