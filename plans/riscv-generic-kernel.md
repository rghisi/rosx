# RISC-V shared kernel code — one copy of the port code, in `riscv-generic-kernel`

> **Status:** planned (2026-12-26). Written against `main@b6f42f3`. Nothing in this plan is built yet.
> **Origin:** `docs/todo/riscv-generic-extraction-after-riscv32.md` and `docs/decisions/riscv32-copies-riscv64-before-extracting.md`. The maintainer chose a new crate named `riscv-generic-kernel`.
> **Evidence base:** `diff` of `arch/riscv/riscv64/src` against `arch/riscv/riscv32/src`, `arch/riscv/riscv-generic/`, `arch/riscv/riscv-runner/src/lib.rs`, `xtask/arch-rules.txt`, `xtask/style-baseline.txt`, `xtask/src/check_style.rs`, `xtask/src/main.rs`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/riscv64-virt.md` and `docs/architecture/riscv32-virt.md` first.

## Goal

- A. The Rust kernel code that `riscv64` and `riscv32` share exists once, in `arch/riscv/riscv-generic-kernel`.
- B. Each port keeps its `Platform` type, its assembly, its linker script, its target specs and its `init.cfg`.
- C. `riscv-generic` stays free of `kernel`, because `uartd` and `tests-integration` depend on it.

No change to the ABI, `system/`, `protocol/*`, `kernel/` or the 486 floor. No new third-party dependency. `unsafe` tokens move between crates.

## Today

Differences between the two ports at `b6f42f3`:

| File | Difference |
|---|---|
| `interrupt_controller.rs`, `virt.rs`, `init.cfg` | none |
| `elf_arch.rs` | type name; patch width `u64` or `u32` |
| `main.rs` | type names; riscv32 clamps the RAM top with `memmap::ram_top` |
| `cpu.rs` | type name; `FRAME_BYTES` 120 or 60; how the system time is read |
| `interrupts.rs` | clock storage (`AtomicU64`, or two `AtomicU32` words); two `scause` constants |
| `boot.S`, `trap.S`, `context_switching.S` | register width |

- `riscv-runner` already serves both widths from one `RiscvRunner`. The todo's "runner body" item needs no work.
- `HAZARD_ROOTS` in `xtask/src/check_style.rs` covers `arch/riscv/riscv32/` and no shared RISC-V crate, so moved code would lose the `AtomicU64` ban.
- The `unsafe` baseline holds `riscv-generic` 9, `riscv32` 18 and `riscv64` 18.
- `cargo test --workspace` is how unit tests run, so a new workspace member is compiled for the host.

## Design

`riscv-generic-kernel` depends on `kernel` and `riscv-generic`. The two ports depend on it. Nothing else does.

| Module | Holds | Host build |
|---|---|---|
| `virt` | `PLIC`, `S_CONTEXT` | yes |
| `interrupt_controller` | `PlicController` | yes |
| `elf_arch` | `RiscvElfArch`; patches a `usize`; `fence.i` gated on a RISC-V target | yes |
| `clock` | system time, timebase, next deadline | yes |
| `boot` | FDT intake, `memory_blocks(tree, image_end)`, the body of `kernel_main`, generic over `P: Platform` | `memory_blocks` yes |
| `cpu` | `RiscvCpu`; `FRAME_BYTES` is 15 × `size_of::<usize>()` | no, RISC-V only |
| `trap` | `TrapFrame`, `trap_dispatch`, the timer arm | no, RISC-V only |

- **Clock.** Both widths use two `AtomicU32` words and the `riscv_generic::tick` arithmetic. The read is the high-low-high retry. It is sound on one hart, where the timer handler is the only writer and runs with SIE=0 (`docs/decisions/riscv-single-hart-no-smp.md`). The timebase is an `AtomicUsize`, which keeps each port's current width. This changes `riscv64`, which uses `AtomicU64` today.
- **Causes.** The interrupt bit is `1 << (usize::BITS - 1)`.
- **Link symbols.** The port passes `kernel_phys_end` to `boot` as a number, so host builds reference no linker symbol. `swap_context` and `trap_vector` stay defined by the port's assembly.
- **Gates.** `arch/riscv/riscv-generic-kernel/` joins `HAZARD_ROOTS` in the step that creates it. Each step that moves `unsafe` adds the decision record in the same commit (`record-unsafe-or-baseline-raise`).
- **Naming.** `AGENTS.md` asks for one `<family>-generic` crate. RISC-V gets two, split by who may link them. `riscv-generic` keeps its name; the rename to `riscv-generic-user` is tracked in `docs/todo/riscv-generic-rename-to-riscv-generic-user.md`.

**Unverified:** a `#[unsafe(no_mangle)]` `trap_dispatch` in a library crate links against the port's `trap.S`. M3's build and boot settle it.

## Milestones

Every milestone from M1 on ends with the same **RISC-V gate**: `cargo xtask check` is green, and for `A` in `riscv64` and `riscv32`, `cargo xtask build A`, then `ROSX_ARCH=A ROSX_KERNEL_ELF=$PWD/target/rosx-A/release/A cargo test -p tests-integration -- --test-threads=1` passes.

### M0 — pin the behaviour
No code change. The port code is assembly and hardware glue, so the integration suites are its characterisation tests. Record both results. Ubuntu's `qemu-system-misc` lacks the riscv32 firmware; the `opensbi` package has it.
Gate: the RISC-V gate on the unchanged tree.

### M1 — create the crate; move the controller and the ELF code
Add the workspace member, its `arch-rules.txt` line and the two new arrows, and the `HAZARD_ROOTS` entry. Move `virt`, `interrupt_controller` and `elf_arch`; delete the port copies.
Gate: the RISC-V gate.

### M2 — move the clock
Add `clock` with host tests for the carry and the deadline that has passed. Both ports use it. The timer path stays in each port.
Gate: the RISC-V gate.

### M3 — move the CPU and trap code
Add `cpu` and `trap`. Each port keeps its `global_asm!` lines.
Gate: the RISC-V gate.

### M4 — move the boot sequence
Add `boot` with host tests for `memory_blocks` over the FDT fixtures. Each port's `main.rs` keeps the `Platform` impl, the `global_asm!` of `boot.S`, the panic handler and a `kernel_main` that calls `boot`.
Gate: the RISC-V gate.

### M5 — docs and records
Update `AGENTS.md` (platform status and the crate convention), `docs/architecture/riscv64-virt.md`, `docs/architecture/riscv32-virt.md` and `docs/rationale/riscv-machine-seams.md`. Set `riscv32-copies-riscv64-before-extracting.md` and `riscv32-time-is-per-port-32-bit-atomics.md` to `superseded`, with a new decision record for the crate. Delete `docs/todo/riscv-generic-extraction-after-riscv32.md`.
Gate: `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- Renaming `riscv-generic` to `riscv-generic-user`: `docs/todo/riscv-generic-rename-to-riscv-generic-user.md`.
- Merging the assembly files of the two widths.
- A RISC-V MMU port (`plans/mmu-roadmap.md`).
