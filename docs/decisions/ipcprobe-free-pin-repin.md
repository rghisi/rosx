---
status: decided
date: 2026-12-23
revisit-when: the app set changes enough to move either number again, or a pin starts failing on growth that is not legitimate
---

## Question

The IPC bug-fix plan adds the `ipcprobe` app to the riscv64 roster, and the full `cargo xtask verify` riscv64 phase fails `rom_release`: the merged tree measures free 253158 KiB (pin 253426). Regression, or stale baselines?

## Chosen

Stale baselines. The base tree (the plan's merge commit, no fixes) measures free 253423 KiB and passes; the fixed tree measures free 253158 KiB, stable across three runs. The growth is the plan's own footprint: the new `ipcprobe` app (178 KiB, the largest in the roster — it rides the TCP and IP clients), 36 apps relinked against the changed usrlib (+0.5–1.1 KiB each), and +260 B of kernel text. The ROM grows 3420 → 3619 KiB, and riscv64 is the diskless port whose whole app set rides in the ramfs root, so the app-set growth lands on free RAM (the ramfs amplification `vfsd-cap-and-free-pin-raise.md` recorded). The release invariant was verified on the fixed tree before re-pinning: one release per boot (3619 KiB), the held ROM back on the heap, no `BAD-FREE`, no `[IRQGUARD]`, and all eight `ipc_bugs` cases pass on riscv64 (the NE2K cases skip by their guard; a3, b2, b2-bench and the help case run for real). Re-pinned to the measured reality: riscv64 253426 → 253158. The x86_64 (127775) and x86_32 (128134) pins and the `ps_listing` vfsd cap (6144) are untouched — x86 keeps its apps on the FAT boot disk, and the vfsd cap held on the riscv64 run. This is the revisit trigger both earlier pin records predicted.

## Alternatives

Treat the failure as a regression and drop `ipcprobe` from the riscv64 roster — rejected: the app is the plan's reproduction vehicle for every IPC bug, and the growth is the feature. Raise `FREE_SLACK_KIB` — rejected: the slack covers boot-to-boot noise (the base run sits 3 KiB under its pin), not 265 KiB of legitimate app-set growth.

## Consequences

The pins ratchet again: a future app-set change that moves either number re-pins it with a decision record in the same commit. A missing ROM release still leaves free a full ROM (3619 KiB) lower, far below the pin.
