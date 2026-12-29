# IRQ lines per port — each port says which interrupt lines user space may take

> **Status:** planned (2026-12-29). Written against `main@c16b3bc`. Nothing in this plan is built yet.
> **Amended 2026-12-29** at the maintainer's request, after V: M3 adds the psx runner's stale working-RAM cleanup — the V-phase failure diagnosis (`plans/irq-lines-per-port-impl.md`, V) showed the leak is a recurring host trap.
> **Origin:** the psx CD-ROM design needs IRQ 2 in a user daemon, and `system` refuses it. The maintainer asked for this fix, planned and delivered on its own, ahead of that work.
> **Evidence base:** `system/src/irq.rs`, `kernel/src/platform/interrupt.rs`, `kernel/src/syscall/hosts.rs`, the six `InterruptController` implementations, `apps/{uartd,ne2kd}/src/main.rs`, `xtask/arch-rules.txt`. A trial implementation (commit `8b3bda5`, reverted) passed `cargo xtask check`; on it the x86_64, x86_64-mmu, x86_32 and riscv64 integration suites of `cargo xtask verify` passed, and riscv32 did not start (the local QEMU had no `opensbi-riscv32` firmware). The psx suite was not run.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/scheduling-and-interrupts.md` first.

## Goal

A. Each interrupt controller declares the lines user space may subscribe. The kernel enforces that set.
B. `system` keeps only the contract: `MAX_IRQ`, the source names and the event frame.
C. psx offers its CD-ROM line (2) and keeps its kernel tick (6).
D. The psx runner removes the emulator's stale working-RAM files before each session, so a killed session cannot fill the host's `/dev/shm` and SIGBUS the next one (amendment, 2026-12-29).

No change to syscall numbers, error codes or the event frame. `system` loses one function, `irq::is_subscribable`. No new `unsafe`. Nothing changes for the 486 floor.

## Today

- `system::irq::is_subscribable` admits `3..=7 | 9..=15` on every port. The lines it refuses (0, 1, 2, 8) are PC facts: timer, keyboard, cascade, RTC.
- `subscribe` and `clear` in `kernel/src/platform/interrupt.rs` call it.
- psx therefore refuses IRQ 2, its CD-ROM line.
- psx also admits IRQ 6, which is its kernel tick (`TICK_IRQ`, `arch/mips/psx/src/virt.rs`). `subscribe` replaces the registered handler and leaves the line masked after each dispatch, so a user task could stop the tick. **Unverified:** this is from reading the code and was not run.
- `uartd` and `ne2kd` call `is_subscribable` before they subscribe. In `ne2kd` the call also keeps the `SOURCE_NAMES` index in range.

## Design

```rust
pub trait InterruptController {
    const MAX_IRQ: u32;
    const VECTOR_BASE: u8;
    const USER_LINES: u16;
    ...
}
```

`install::<C>()` stores `C::USER_LINES`. `subscribe` and `clear` refuse a line outside it, and refuse every line before a controller is installed.

The controller holds the set because it already holds the port's line facts, and `interrupt.rs` already learns the controller type at `install`. The alternative, a `Platform` const beside `IO_POOL`, would need a second path into these free functions.

| Port | Set | Change |
|---|---|---|
| x86 (PIC, APIC, 486 PIC) | `0xfef8`, one constant `PC_USER_IRQ_LINES` in `x86-generic` | none |
| riscv (PLIC) | every line but the timer's 0 | **newly admits 1, 2 and 8** |
| psx | the wired lines 0–10 but the tick's 6 | admits 0, 1, 2 and 8; refuses 6 and 11–15 |

**For the reviewer:** the riscv row states the port's own fact. To keep today's behaviour instead, give riscv `0xfef8`.

Two consequences:

- `x86_64-generic` gains a dependency on `x86-generic`, and `xtask/arch-rules.txt` records the arrow.
- `TIMER_IRQ` moves from `riscv-generic-kernel`'s `trap.rs` to `virt.rs` and is re-exported. `trap` is compiled only for riscv targets, and the controller also builds for the host.

The daemons stop judging lines: the kernel is the single authority. Both take the source name with `SOURCE_NAMES.get`, so an out-of-range line cannot panic.

## Milestones

### M0 — pin the behaviour
Run the existing pins on the unchanged code: `system`'s `reserved_lines_are_not_subscribable`, the kernel's `subscribe_*` and `clear_*` tests, and the psx suite.
Gate: `cargo xtask check`; the psx suite (`ROSX_ARCH=psx`, the command in `.github/workflows/ci.yml`).

### M1 — the controller owns the set
The trait const, the kernel check, the six implementations, the manifest and `arch-rules.txt` lines, the `TIMER_IRQ` move. Tests: a mock controller whose set differs from the PC's proves the kernel follows it; one test pins the x86 set; one pins that psx offers 2 and not 6.
Gate: `cargo xtask check`.

### M2 — `system` keeps the contract only
Remove `is_subscribable` and its test. Drop the pre-check in `uartd` and `ne2kd`. Update `docs/architecture/{scheduling-and-interrupts,psx,input}.md`: the new invariant, and the claims that SIO1 has no subscribable interrupt. Add the two new paths to the design-review subsystem map.
Gate: `cargo xtask check`.

### M3 — the runner clears the stale working-RAM files (amendment, 2026-12-29)
The pinned emulator maps the PSX working RAM as `/dev/shm/pcsx-redux-wram-<pid>` (8 MiB, `MAP_SHARED` tmpfs); a session the harness kills leaks its file, and a full tmpfs makes every new session die with `SIGBUS` (`BUS_ADRERR`) on first touch — the V-phase failure of 2026-12-29. `PsxRunner::prepare` removes the `pcsx-redux-wram-*` files whose PID is no longer running (`/proc/<pid>` absent) before the session; a live session's file is never touched, and a removal failure never fails the run. The selection is a pure function over a directory and a liveness oracle, unit-tested with a fake directory and oracle; `docs/architecture/psx.md`'s Platform treaty paragraph gains the line, and `docs/todo/psx-emulator-leaks-wram-shm-file.md` is deleted in this commit (the fix completes the work it tracks).
Gate: `cargo xtask check`; the psx suite (the runner is on every psx session path).

### V — merge evidence
`cargo xtask verify` and the psx suite, through the `xtask-verify` skill, on the final head. A host whose QEMU lacks `opensbi-riscv32-generic-fw_dynamic.bin` cannot run riscv32.

## Out of scope

- Ownership of a subscription: any task may subscribe an admitted line and take it over (`docs/todo/irq-subscribe-has-no-owner.md`).
- Moving `sio1d` to IRQ 8.
- A driver that receives IRQ 2: `psx` CD-ROM, planned separately. Until it exists, delivery of that line is untested.
