---
status: decided
date: 2026-12-24
revisit-when: the app set changes enough to move either number again, or a pin starts failing on growth that is not legitimate
---

## Question

The usrlib IPC API plan (`plans/usrlib-ipc-api.md`, M1–M10) makes the full
`cargo xtask verify` riscv64 phase fail `rom_release`: the merged tree
measures free 253017 KiB against the pin 253158 (free + 24 slack). The first
full verify on the plan's head (`v-verify`, head `bf29d8cb`) is the first
riscv64 integration run since the 253158 re-pin. Regression, or stale
baselines?

## Chosen

Stale baselines, attributed by measurement the way
`ipcprobe-free-pin-repin.md` prescribed. The base tree (merge base
`055c5d03`, no plan commits) measures free 253172 KiB and passes, sitting
14 KiB above the pin; the plan head measures free 253017 KiB, stable across
three runs (the failing verify plus two by-hand runs). The growth is the
plan's own footprint: the typed IPC machinery grows every migrated app
(riscv64 user ELFs net +190 KiB across the roster — bench +28088, shell
+16336, ipd +13480, blockd +11000, ne2kd +9664, tcpd +8472 are the largest
climbs), and riscv64 is the diskless port whose whole app set rides in the
ramfs root, so the growth lands on free RAM (the ramfs amplification
`vfsd-cap-and-free-pin-raise.md` recorded; the ROM grows 3693 → 3813 KiB).
The release invariant itself held on the plan head before re-pinning: one
release per boot (3813 KiB, the ROM page-rounded), the held ROM back on the
heap, no `BAD-FREE`, no `[IRQGUARD]` — every assertion before the floor
passes; only the floor is stale. Re-pinned to the measured reality:
riscv64 253158 → 253017. The x86_64 (127775) and x86_32 (128134) pins are
untouched — both x86 phases of the same verify pass with them, x86 keeps
its apps on the FAT boot disk, and the growth lands differently there. This
is the revisit trigger both earlier pin records predicted.

## Alternatives

Treat the failure as a regression in the release path — rejected: the
release assertions all hold on the plan head, and the base tree passing
with the same test pins the regression to app-set size, not kernel
behaviour. Raise `FREE_SLACK_KIB` — rejected: the slack covers
boot-to-boot noise (the base run sits 14 KiB under its pin), not 155 KiB
of legitimate app-set growth.

## Consequences

The pins ratchet again: a future app-set change that moves either number
re-pins it with a decision record in the same commit. A missing ROM release
still leaves free a full ROM (3813 KiB) lower, far below the pin.
