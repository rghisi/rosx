# The x86_64-mmu port (R1) — a twin of x86_64 on page tables the kernel owns

> **Status:** built (2026-12-26). Written against `main@2f3b246`; M0, M1, M2, M3 and V executed on `claude/funny-babbage-0ufezs` in PR #253. Evidence log: `plans/x86-64-mmu-port-impl.md`.
> **Origin:** roadmap step R1 (`plans/mmu-roadmap.md`). MMU work needs its own port, so that `x86_64` keeps its behaviour.
> **Evidence base:** `arch/x86/x86_64/`, `arch/x86/x86-runner/src/{lib,main}.rs`, `arch/runner-registry/src/lib.rs`, `arch/runner-core/`, `xtask/src/{arch,main,boot_image,boot_disk}.rs`, `xtask/{arch-rules,style-baseline}.txt`, `tests-integration/`, `arch/x86/x86-bootloader/{common/src/pagetable.rs,stage2/src/}`, `.github/workflows/ci.yml`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/memory-models.md` and `docs/architecture/boot-media-and-harness.md` first.

## Goal

- (A) The crate `x86_64-generic` holds the x86_64 code that stays the same in both ports.
- (B) `x86_64-mmu` is a registered port. It runs the same app binaries and the same integration suite as `x86_64`.
- (C) `x86_64-mmu` runs on page tables that its kernel builds, with the mappings of the boot loader.

`x86_64` does not change its behaviour. No ABI change, nothing in `system/` or `protocol/*`, no new third-party dependency, no change to the 486 floor. There is no protection yet: that is roadmap step R2.

## Today

- `arch/x86/x86_64/src/` holds `apic.rs`, `interrupt_controller.rs` and `elf_arch.rs`, which import nothing from the rest of the port, and `cpu.rs`, `interrupts.rs`, the assembly files and `main.rs`, which belong together.
- `framebuffer.rs` and `terminal_fonts.rs` are detached (`#[expect(dead_code)]`, `docs/todo/vesa-framebuffer-successor.md`).
- Stage2 builds the page tables (`fill_identity_map`: 2 MiB pages, 0 to 4 GiB, mapped low and in the higher half). It removes them from the usable memory map (`stage2/src/main.rs`, `carve`), so the kernel never allocates them.
- Several places choose behaviour by port name: `Arch` in `x86-runner` (name, QEMU binary, facts, `-d cpu_reset`), `Stage2Flavor::for_arch` (`xtask/src/boot_image.rs`), `chain_bins` (`tests-integration/src/fat_disk.rs`), `Console::for_arch` (`tests-integration/src/console/mod.rs`) and the pinned free memory in `tests-integration/tests/rom_release.rs`.
- `cargo xtask verify` runs every registered port. `cargo xtask check` unit-tests with `x86_64`.
- The ROM path is `target/<user_dir_name>/rom.img`. The boot disk path is `target/<kernel_dir_name>-boot-disk.img`.

**Unverified:** that no other place chooses by port name (settle at M0 with `grep -rn '"x86_64"' --include=*.rs xtask tests-integration arch`, and by running the suite on the twin at M2).

## Design

### The shared crate

`arch/x86/x86_64-generic` takes `apic.rs`, `interrupt_controller.rs`, `elf_arch.rs` and the boot-information readers of `main.rs` (`boot_info_initrd`, `boot_info_memory`; `kernel_phys_end` is passed in). The crate holds code that stays the same when user mode arrives.

CPU setup, interrupt table setup, syscall entry, context switch and first task entry stay in each port, because roadmap step R3 changes them. The two ports start with copies of them. A fix there must be made in both until they differ.

The framebuffer and its fonts stay in `x86_64`: they have no caller, and a copy or a library export would give them none.

The `comments` baseline only goes down, so a new file cannot carry today's comments. A moved or copied file drops them. Assembly comments stay. A rationale that is still needed goes to `docs/rationale/`. The `unsafe` counts of the two new crates need decision records.

`AGENTS.md` gets one sentence: `<architecture>-generic` holds code shared by the ports of one architecture.

### The port

| Fact | Value |
|---|---|
| name | `x86_64-mmu` |
| directory | `arch/x86/x86_64-mmu/` |
| package and binary | `rosx-x86_64-mmu` |
| kernel target spec | `arch/x86/x86_64-mmu/rosx-mmu.json` (a copy of `rosx.json`; its stem gives `target/rosx-mmu/`) |
| user target spec and dir | those of `x86_64`, so the app binaries are the same |
| memory model | `memory_flat::FlatMemory` |

The two ports share one ROM path, because they share the user dir. The content is the same while their `init.cfg` files are equal. An `xtask` test pins that they are equal; `docs/todo/x86-64-ports-share-one-rom-path.md` tracks the split.

The port is not added to the release assets.

### The tables

The port holds the six tables of `fill_identity_map` in a static, page-aligned array in `.bss`. `kernel_main` fills it with its physical address (virtual address minus `0xFFFF800000000000`) and loads CR3 before `Kernel::new`, with interrupts off. It reads CR3 back and prints `[MMU] tables root=<address>`.

The port depends on `rosx-boot-common` for `fill_identity_map`, which has host unit tests. The mappings are then equal to the loader's by construction, so a fault points at the switch. Step R2 needs 4 KiB pages and replaces this call.

## Milestones

### M0 — pin the behaviour
Run the suite on `x86_64` and record the kernel size. Settle the **Unverified:** item in `plans/x86-64-mmu-port-impl.md`.
Gate: `cargo xtask check` and `cargo xtask test` pass on unchanged code.

### M1 — `x86_64-generic`
Move the files and functions, add the workspace member and the dependency arrows, the `unsafe` records and the `AGENTS.md` sentence.
Gate: `cargo xtask check` and `cargo xtask test` pass; the kernel size is recorded against M0.

### M2 — the twin
The new crate without any table code, `x86-runner`, `runner-registry`, `xtask` (stage flavor, usage text, the `init.cfg` equality test), the test harness, its own pinned value in `rom_release`, the arch rules, the CI build and integration jobs.
Gate: `cargo xtask check` passes; `ROSX_ARCH=x86_64-mmu cargo xtask test` passes; `cargo xtask test` passes.

### M3 — kernel-owned tables
The static tables and the CR3 load. An integration test asserts the `[MMU]` line on `x86_64-mmu` and skips elsewhere. Update `docs/architecture/memory-models.md`, the platform list in `AGENTS.md` and the roadmap.
Gate: the gate of M2.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head.

## Out of scope

Protection of any page, 4 KiB pages, fault handling (R2), user mode (R3) and `memory/paged`.
