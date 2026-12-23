---
status: decided
date: 2026-12-21
revisit-when: the app set changes enough to move either number again (new apps, a large library change), or a pin starts failing on growth that is not legitimate
---

## Question

The `ps_listing` vfsd memory cap (4096 KiB) and the `rom_release` riscv64 free pin (255650 KiB) fail on the kernel-pipes branch. Regression, or stale baselines?

## Chosen

Stale baselines, not a regression. The riscv64 app set grew from 2288 KiB on `main` to 3187 KiB on this branch (`cat` and `wc` are new, the bench gained the `pipe_path` window, the shell gained the pipeline controller, and every app relinked against the usrlib stdio module). riscv64 is the diskless port, so the whole app set rides in vfsd's ramfs root — x86 keeps its apps on the FAT boot disk and its vfsd stays at 325 KiB, far under the cap. The ramfs amplifies the app-set growth: vfsd measured 3250 KiB on `main` and 5257 KiB here. The pins are raised to the measured reality: the vfsd cap 4096 → 6144 KiB, the riscv64 free pin 255650 → 253706 KiB. The release invariant itself is untouched and still pinned exactly: one release per boot, the page-rounded ROM region, after every boot-plan step and before the prompt.

## Alternatives

Treat the failure as a regression and shrink the app set — rejected: the growth is the feature (pipes code in every app, two new apps, a new bench window). Make the cap arch-conditional — rejected: one constant keeps the test's shape, and the claim text now names the diskless shape it bounds. Raise `FREE_SLACK_KIB` — rejected: the slack covers boot-to-boot noise, not two megabytes of legitimate growth.

## Consequences

The cap flags any vfsd growth beyond 887 KiB above the measured 5257 KiB; the free pin still flags a missing ROM release, which leaves free a full ROM (3188 KiB) lower, with 24 KiB of noise slack. Both pins ratchet: a future app-set change that moves either number again re-pins it with a decision record in the same commit.
