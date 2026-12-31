---
priority: low
date: 2026-12-29
trigger: a test or tool compares `target/<arch>-user/release/` ELFs against the packed boot artifacts again
---

# `cargo xtask check` rebuilds the psx user apps unstripped, in place

`cargo xtask build psx` builds the user apps, strips them in place, packs the ROM and writes `disc.iso` from the stripped ELFs. `cargo xtask check` also builds the psx user-app surface (for the MIPS-I audit) but does not strip — so a gate run after a build silently replaces the stripped boot-artifact ELFs in `target/rosx-psx-user/release/` with unstripped ones (measured on the M3 tree: `mem` 55672 → 123312 bytes) while `disc.iso` still carries the stripped copies. The CI psx job is unaffected (it runs `build psx` immediately before the suite), but a local `build → check → suite` sequence fails any test that compares the release ELFs against the disc.

Observed by `tests-integration/tests/cd_rom_flow.rs`, whose failure message now names this trap. A fix would have the gate's app build either strip too or build into an audit-only directory; both touch the shared xtask build machinery, so this stays a todo until it bites a second time.
