---
priority: normal
date: 2026-12-13
trigger: the RISC-V port is planned, or a third arch family is added
---

# Arch registry for new families

`plans/arch-family-dirs.md` nests the x86 directories under `arch/x86/` and edits the path literals in `xtask/src/{arch,boot_image,check_arch,check_style}.rs` and `tests-integration/src/arch.rs` by hand. A new family would repeat that: `xtask` and `tests-integration` depend on the crate `x86-runner` by name, and the arch table in `xtask/src/arch.rs` lists only the two x86 widths.

Work: give the arch table one place that derives a family's root (`arch/<family>/`), its target specs and its runner, and make the runner an interface the table selects, so a RISC-V runner is an addition rather than a rewrite. Keep `kernel/` untouched: this is `xtask` and harness work.

Default until then: literal path edits per family, as the plan does.
