# RISC-V 64 port on QEMU virt — implementation evidence log

Parent document: `plans/riscv64-virt-port.md`. Base: `main@d68d2c3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Spike host differs from the plan's "Today" spikes.** The plan's four spikes ran on QEMU 8.2.2 / OpenSBI v1.3 / SBI runtime 1.0. This M0 re-proves every one of them on **QEMU 10.2.1 / OpenSBI v1.8 / SBI runtime 3.0** (`-machine virt -cpu rv64 -smp 1 -m 128M`, default firmware, `-kernel` ELF linked at `0x80200000`, a 64-byte `-initrd`). All facts hold; the deviations below are recorded.
- **`medeleg` is `0xf4b509` here, not `0xf0b509`.** OpenSBI v1.8 prints `MEDELEG = 0xf4b509`, `MIDELEG = 0x1666`. Bit 3 (breakpoint) is delegated in both the plan's value and this one, so the conclusion (S-mode `ebreak` traps to `stvec` with `scause = 3`) is unchanged. `medeleg` is an M-mode CSR and cannot be read from S-mode, so delegation is proven **functionally** (the `ebreak` trap arrives at `stvec`), not by reading the CSR.
- **`sbi_get_version` (BASE, FID 0) returns `0` on SBI runtime 3.0**, where the plan's SBI 1.0 returned a packed version. The DBCN probe (EID `0x44434E43`, FID 0) returns `-2` (`SBI_NOT_SUPPORTED`) even though OpenSBI's banner lists `dbcn`. Console output stays the SBI **legacy putchar** (EID `0x01`, FID 0), exactly as decision `riscv-console-output-is-sbi-legacy-putchar` already names; the version/DBCN anomalies do not change that.
- **M0 adds one test, not three pins.** The plan asks to pin `PortAuthority`, the x86 runner command lines and RISC-V `e_machine` acceptance. The first two are already pinned by existing tests (recorded under M0, not duplicated); only the `e_machine` pin is new code.
- **The runtime FDT carries OpenSBI's own nodes.** The FDT OpenSBI passes at `a1` has `reserved-memory` / `mmode_resv0@80040000` / `mmode_resv1@80000000` that a bare `qemu-system-riscv64 -machine virt,dumpdtb` fixture lacks. M3's bounds-checked parser must treat these as reserved ranges (it already plans to read `/reserved-memory` and `/memreserve/`), and M3's `dumpdtb` fixture should be captured from a real `-kernel` boot or supplemented, so the fixture matches what the kernel actually sees.
- **`timebase-frequency` lives under `/cpus`, not at the root**, in both the runtime FDT and the `dumpdtb` fixture (value `10000000`). M3's parser must look for it under `/cpus`.

## Milestones

### M0 — pin the behaviour

**Prerequisite (`plans/harness-console-channels.md`).** Executed and landed: `tests-integration` has the `OutputChannel` and `KeyInjector` seams (commit `63ca205`, PR #233). The plan branch base `d68d2c3` predated it, so `origin/main` (through #234) was merged into `claude/hopeful-faraday-57cpwd` (merge commit `e4bf62e`) before M0 work began. The prerequisite is present and verified.

**Edits.** One new test, `kernel/src/elf/mod.rs::elf::tests::accepts_a_riscv_e_machine`: builds a minimal ELF64 with `e_machine = 0xF3` (EM_RISCV) and asserts both `inspect` and `load_into` accept it (the loader does not gate on `e_machine`; the entry point is treated as an in-image offset). This pins that today's `kernel/src/elf` loads a RISC-V image without change.

**Already pinned — recorded, not duplicated.**
- `PortAuthority` behaviour (`kernel/src/port_authority.rs`, 20+ tests): acquire admits a pool span and a strict subrange, rejects an out-of-pool range and a range straddling two entries, answers busy on an overlap with another task's grant, is idempotent for the holder already covering the range, releases (handing the range to the next holder), revokes (freeing the range), and fails beyond capacity / answers busy before capacity on a full table.
- Revoke at termination on both paths (`kernel/src/lifecycle/mod.rs`): `terminate_runs_the_five_teardown_steps_in_order` (Exit) and `kill_of_a_ready_task_teardowns_then_retires` (Kill), both driving `ForRevokingPortGrants`.
- x86 runner command lines (`arch/x86/x86-runner/src/lib.rs`, 22 tests): `pinned_full_vector_interactive_x86_64`, `pinned_full_vector_interactive_x86_32`, `pinned_full_vector_headless_x86_64`, `pinned_full_vector_headless_x86_32`, and the `ne2k_isa` / `ne2k_pci` attach variants.

**Gates.**
- `cargo xtask check` → **PASS**, exit 0, head `77089ce` (clean tree, suite `m0-check`, log `target/suite-logs/m0-check.log`). An earlier run at `e4bf62e` also passed but the tree was dirty with the new test; the verdict above belongs to the committed head.
- `cargo test -p kernel -- --test-threads=1` → **735 passed; 0 failed** (includes `elf::tests::accepts_a_riscv_e_machine`, confirmed individually: 1 passed).
- The spike transcript is below.

**Spike.** A throw-away `#![no_std]` crate at `/tmp/opencode/riscv-spike` (not committed) linked at `0x80200000`, run under `qemu-system-riscv64 -machine virt -cpu rv64 -smp 1 -m 128M -display none -kernel <elf> -initrd <64B> -serial stdio -no-reboot` with an injected `'X'` on stdin. It re-proves the plan's "Today" spike facts and adds the trap-handling lessons M4/M5 need.

Re-proven facts (QEMU 10.2.1 / OpenSBI v1.8 / SBI runtime 3.0):

- **Entry.** `a0` = hart id = `0`, `a1` = FDT pointer = `0x87e00000` (at 128 MiB), `sstatus` = `0x8000000200006000`, **`sstatus.SIE` = 0 at entry**. Boot-hart ISA `rv64imafdch_zic64b_…_sstc_…` (includes `sstc`, `zicntr`).
- **FDT (runtime, as OpenSBI passes it).** Root props `#address-cells`, `#size-cells`, `compatible`, `model`. **`timebase-frequency` = `10000000` is a property of `/cpus`** (depth 2), not the root — same in the `dumpdtb` fixture. **`/chosen`** carries `linux,initrd-start` = `0x84200000` and `linux,initrd-end` = `0x84200040` (both 64-bit, len 8), plus `stdout-path` and `rng-seed`. OpenSBI adds `reserved-memory`, `mmode_resv0@80040000`, `mmode_resv1@80000000`. Devices present: `serial@10000000`, `plic@c000000`, `clint@2000000`.
- **`ebreak` / `medeleg`.** Bit 3 delegated (OpenSBI prints `MEDELEG = 0xf4b509`). A norvc `ebreak` (`0x00100073`) traps to `stvec` with `scause = 3` and **`sepc` advances 4**; a `c.ebreak` (`0x9002`) traps with `scause = 3` and **`sepc` advances 2**. The advance rule the kernel must use: **instruction length is 4 when `instr & 3 == 3`, else 2.**
- **Timer / tick.** `rdtime` is readable in S-mode (OpenSBI sets `mcounteren.TM`): a direct read returned `0xb072b`. SBI legacy `set_timer` (EID `0x54494D45`, FID 0, `a0` = absolute time) returns `0` (success). The S-timer interrupt (`scause = 0x8000…5`, `sie.STIE` bit 5) is delegated via `mideleg` and delivered; re-armed from the handler at 100 Hz it counted **84 ticks** in a short run. The timer is 10 MHz.
- **UART IRQ.** With `IER = 1` on the 16550 at `0x10000000`, PLIC priority for source 10 = 1, the enable word at `0x0c002080` (hart 0, S-mode context 1) bit 10 set, threshold at `0x0c201000` = 0 and `sie.SEIE` (bit 9) on, an injected `'X'` raised an external interrupt (`scause = 0x8000…9`): **claim at `0x0c201004` returned 10 and the byte read from `0x10000000` was `'X'`.**
- **Console / SBI.** SBI legacy putchar (EID `0x01`, FID 0) works. `sbi_get_version` (BASE FID 0) returned `0`; the DBCN probe returned `-2` — both anomalies recorded under Decisions taken; neither affects the legacy-putchar console decision.

Trap-handling lessons for M4/M5 (each cost real rework in the spike; see Friction log):

1. **The trap vector must be 4-byte aligned with `stvec[1:0] = 0` (Direct).** A Rust function on RV64C can be only 2-byte aligned, so `trap_handler as usize` had `[1:0] = 0b10` (a reserved mode); writing it to `stvec` sent every trap into OpenSBI's silent kernel re-entry loop. Fix: a `.balign 4` assembly trampoline (`trap_vector: call trap_handler; sret`) as the `stvec` target.
2. **The trap handler must be an ordinary function called from the trampoline, not an inline `sret` marked `options(noreturn)`.** `noreturn` lets the compiler omit the function epilogue, so the callee-saved registers (`s1`–`s5`) the handler clobbers are never restored; after `sret` the interrupted code runs on corrupted registers (observed as a load-access fault on `ld a1, 0x8(s1)` immediately after the timer handler returned). The `call handler; sret` trampoline keeps the normal call/return convention and restores everything.
3. **`mip`, `mcause` and `medeleg` are M-mode CSRs.** Reading them from S-mode raises an illegal instruction (observed as an illegal-instruction loop from `csrr mip`). The S-mode views are `sip`, `scause`, and there is no S-mode read of `medeleg` — delegation is proven functionally.
4. **On an unexpected trap OpenSBI re-enters the kernel at `0x80200000` with `a1 = 0`** (no FDT pointer). The kernel entry must tolerate a null FDT (the spike guards `fdt_ptr != 0`) rather than fault on it.
5. **OpenSBI leaves a pending S-timer interrupt.** The first S-timer trap fires the instant `sstatus.SIE` is set, before the kernel's own first `set_timer`; the trap handler must handle a timer interrupt it has not yet armed.
6. Clean shutdown is SBI SRST (EID `0x53525354`, FID 0); with `-no-reboot` QEMU then exits 0.

Spike transcript (abridged to the load-bearing lines; full run exits 0):

```
Boot HART MIDELEG           : 0x0000000000001666
Boot HART MEDELEG           : 0x0000000000f4b509
[SPIKE] boot 1
a0 hartid: : 0x00 a1 fdt: : 0x0000000087e00000 sstatus: : 0x8000000200006000
[SPIKE] sstatus.SIE at entry: 0
[SPIKE] node cpus
[SPIKE] timebase-frequency found at depth : 2 value 10000000
[SPIKE] node chosen
[SPIKE]   prop linux,initrd-end len 8
[SPIKE] chosen : linux,initrd-end (len 8): 0x0000000084200040
[SPIKE]   prop linux,initrd-start len 8
[SPIKE] chosen : linux,initrd-start (len 8): 0x0000000084200000
timebase-frequency: : 10000000 from-fdt=1 initrd: : 0x0000000084200000..0x0000000084200040
sbi spec: : 0x00000000 dcnp probe: : 0xfffffffe
rdtime direct: : 0x00000000000b072b
[SPIKE] planted ebreaks
[T] enter scause 0x0000000000000003 sepc 0x000000008020165c stval 0x000000008020165c
[T] enter scause 0x0000000000000003 sepc 0x0000000080201660 stval 0x0000000080201660
ebreak1 (norvc): scause=: 0x03 len=: 4 ebreak2 (c.ebreak): scause=: 0x03 len=: 2
[T] enter scause 0x8000000000000005 sepc 0x0000000080201a90 stval 0x0000000000000000
[H] timer rearm next 0x00000000000d2894 rc 0x0000
[SPIKE] first arm next 0x00000000000d44e3 rc 0x0000
[SPIKE] interrupts on, waiting
[T] enter scause 0x8000000000000005 sepc 0x0000000080201c9a stval 0x0000000000000000
[H] timer rearm next 0x00000000000ee88f rc 0x0000
[SPIKE] loop 0x00000001 ticks 2
[SPIKE] uart irq: claimed 10 byte='X'
[X] exit at iterations 84 ticks 84 bytes 1
ticks: : 84 bytes: : 1 last: : X traps: : 87
[SPIKE] done
```

The first S-timer trap (`sepc 0x80201a90`, before `first arm`) is OpenSBI's pending interrupt firing the instant `sstatus.SIE` is set — lesson 5. The UART external interrupt arrives after the 10-trap marker cap, so it is evidenced by the `uart irq: claimed 10 byte='X'` line and the final `bytes: 1`, not by a `[T]` marker.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | spike wrote `trap_handler as usize` to `stvec`; the RV64C function was 2-byte aligned so `stvec[1:0]=0b10` (reserved) sent every trap into an OpenSBI silent re-entry loop (`boot 1..10920`, `a1=0`) | TASK | ~1 round
M0 | spike ended the trap handler with `asm!("sret", options(noreturn))`; the compiler dropped the epilogue, leaving `s1`-`s5` clobbered, and the interrupted code faulted on `ld a1,0x8(s1)` right after the timer handler returned | TASK | ~1 round
M0 | spike read `csrr mip` from S-mode to print trap context; `mip` is M-mode, so it raised an illegal-instruction loop | TASK | 0
M0 | a throw-away `dumpdtb` check-python printed the owning node with an off-by-one and suggested `timebase-frequency` was at the root; re-running with the correct path showed it under `/cpus`, matching the runtime FDT | ENV-TRAP | 0
