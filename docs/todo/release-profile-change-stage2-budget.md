---
priority: normal
date: 2026-12-15
trigger: a release profile change (LTO, `codegen-units`, or both) is proposed or accepted under `docs/decisions/static-dispatch-lto.md`
---

# A release profile change must re-budget stage2 first

PR #224's cause experiment (round 3, recorded in `docs/decisions/scheduler-factory-deletion-text-cost.md`) built the kernel with `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` and `CARGO_PROFILE_RELEASE_LTO=fat`. Under both overrides the stage2 image grows past its fixed boot-sector budget: 71 532 B against the 66 048 B of `0x7E00..0x18000`, and xtask's guard at `xtask/src/boot_image.rs:227` panics after the kernel link ("the stage2 image is 71532 bytes; the 0x7E00..0x18000 budget is 66048").

The first step of any profile change is therefore to re-budget stage2: measure the stage2 image under the new profile on both arches, raise the `0x7E00..0x18000` budget (or shrink stage2 to fit), and re-run the boot tests. The kernel ELFs from the experiment are still valid size evidence — the guard fires after the kernel link — but no boot disk can be produced until the budget is fixed.
