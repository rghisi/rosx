# The MIPS I PlayStation machine seams

## Why this is hard
Four seams in `arch/mips/psx` cross from Rust into the machine with no safe Rust
equivalent: the hardware register window the pinned emulator fixes at
`0x1f80_0000` (RAM_SIZE at `0x1f801060`, DPCR at `0x1f8010f0`, the debug port
at `0x1f802080`), the RAM window itself at `0x8000_0000` whose real size is only observable by
aliasing, the CPU control registers (Status, Cause, EPC, the root counter,
`I_STAT`/`I_MASK`), and the exception vector the kernel must park at
`0x8000_0080` itself. Each needs `unsafe` at exactly one point.

## Invariants relied on
- The register addresses are the pinned PCSX-Redux (`b9df8e0d`) machine's, not
  silicon's: the debug port is an emulator invention, and the claim
  "output works" is an emulator claim only. Nothing in `kernel/` may name them.
- The RAM size is never read from RAM_SIZE: the register reads the same under
  2 MiB and 8 MiB. The size comes from the aliasing probe, which writes sentinels
  above the base, reads the base back, and restores every word it touched. A hit
  at a step names the size; no hit is the emulator's maximum, because its
  `ramSize()` is only ever 2 MiB (mirrored over the whole window) or the 8 MiB
  the `-8mb` setting grants.
- The probe never touches `RAM_BASE + 8 MiB`: that page is outside the mapped
  window, and a write there is a bus error on silicon and undefined on the
  emulator.
- Volatile accesses only: the window is device and shared state, and the compiler
  must not merge, reorder or drop a probe word (`docs/rationale/mmio-window-volatile-access.md`
  is the user-side counterpart).
- `DPCR` is read once and written once with channel 3's enable bit set, preserving
  every other field. The kernel enables it after SIO initialization and before any
  user task starts; the M0 spike read `0x0` and proved a 2340-byte DMA transfer.
- The trap frame (37 words: 32 GPR slots, HI, LO, Cause, EPC, Status) rides the
  interrupted task's own stack, because a context switch inside `exc_dispatch`
  lets another task take its own exception and would overwrite any shared save
  area. The epilogue reloads EPC from the frame after `exc_dispatch` may have
  advanced it, puts the interrupted context's Status bits back from the frame,
  then `rfe` (encoded `0x42000010`: this assembler rejects the mnemonic). The
  Status restore is not ceremony: the pinned emulator moves Status bits 0-3 up
  to bits 2-5 at entry and `rfe` moves them back down, so the interrupted
  context's IE rides in a per-machine register — and a context switch inside
  `exc_dispatch` lets the next task's entry overwrite it. Without the restore,
  a resumed task's `rfe` hands back the wrong IE: idle once came back with
  IE=0, the pending tick never fired again and the machine sat silent in the
  halt spin with `I_STAT` still set. With it, the only IF=1 contexts on this
  port (idle, user code) get IE=1 back and kernel code gets IE=0, the one
  contract every port meets — the same shape as riscv64, whose exit restores
  `sepc` and SPP from the frame before `sret` for the same per-hart reason.
- `swap_context` clears Status IE and EXL on the way in: every resumed task
  enters with IF=0, and EXL clears so a task suspended inside a trap handler
  leaves the machine canonical for whoever runs next. A fault in a branch delay
  slot (`Cause.BD`) is refused loudly: with the delay filler off, slots hold no
  `ll`/`sc`.
- The syscall return hands IE back: the frame's Status slot carries the
  interrupted context's IE in bit 2 (the position the pinned emulator shifts
  it into at entry), and the `EXC_SYSCALL` arm ORs `STATUS_IE_SHIFTED` into
  it, so every user task becomes preemptible after its first syscall — the
  same hand-back x86_64's syscall path performs at the user boundary. Kernel
  tasks never execute `syscall`, so kernel code keeps IF=0. Without the
  hand-back a user task that never blocks is unpreemptable: it takes no tick,
  scheduler time freezes, and a pure spin loop livelocks the machine.
- `I_STAT` clears write-1-to-KEEP on the pinned emulator (its source's net
  effect) while silicon documents write-1-to-clear; `calibrate_istat` settles
  which one the running machine implements with a one-shot root-counter probe
  at boot, before any interrupt is enabled, and the controller's `eoi` writes
  under the settled policy.
- Kernel code runs with IF=0 (the port-wide invariant): no kernel
  read-modify-write atomic ever runs with interrupts on, and
  `-C passes=lower-atomic` stays safe. The tick (root counter 2) is not
  confined to idle's spin — user code runs with IE=1 after its first syscall
  too — but those are not kernel contexts; a kernel atomic's safety needs only
  that kernel code runs with IF=0. Corollary: a
  busy-waiting kernel task is always runnable, starves idle (`pick_next` falls
  back to idle only when nothing is runnable) and freezes scheduler time after
  the first tick — tick evidence must not busy-wait; the tick handler itself
  observes the ticks.
- SIO1 is the console after `sio::init()`: bring-up is `CTRL=RESET`, a bounded
  spin, then `MODE=0`, `BAUD=0`, `CTRL=TXEN|DTR|RXEN|RTS`; TX polls `SR_TXRDY`
  with a bounded spin and drops the byte on exhaustion — a serial hiccup must
  not wedge an IF=0 kernel. The pinned emulator uses the TCP peer as the fifo
  (no TX→RX loopback), so output written before a client connects is dropped;
  a harness must connect and nudge the shell for a fresh prompt.
- The runner parks the emulator's `FirstChanceException` mask at 0. The pinned
  emulator's default mask (`0x1cf0`) includes bit 11, and outside test mode its
  `exception()` path prints "First chance exception" and pauses the whole
  system on any masked exception — before the guest vector runs. This port's
  ll/sc emulation makes CoprocessorUnusable (ExcCode 11) an ordinary program
  event on every user atomic, so a headless run that leaves the default mask
  freezes at the first `ll` of the first loaded app. Zeroing the whole mask,
  not just bit 11, also turns a genuine fault (AdEL/AdES/Inst) into a visible
  kernel panic through the console instead of a silent pause nobody can see.
- The harness console pair shares the one TCP connection with the SIO1 server:
  `SioStdio` reads it with a blocking reader — no read timeout, because the
  guest's quiet spans run ≥ 5 s (the tick-log cadence) and a timed reader dies
  mid-boot the way the first verification client did — and `SioKeys` writes the
  encoded keystrokes. Each session picks its own free port into
  `ROSX_PCSX_SIO1_PORT` before the runner writes the config, and the runner
  gives each port its own portable directory (`pcsx-portable-<port>`), so
  `pcsx.json` is never shared: a by-hand `xtask run psx` (default 45761)
  and a concurrent session's emulator each read their own file.

## What breaks if changed
Reading the size from RAM_SIZE instead of probing reports 2 MiB as 8 MiB (or the
reverse) and the kernel then writes RAM that does not exist. Dropping the restore
leaves sentinels in words the firmware or a later kernel owns. Widening the probe
to `RAM_BASE + 8 MiB` writes an unmapped page. Replacing a volatile with a plain
access lets the probe's read-back be served from a cached earlier value, and the
aliasing goes unseen. A shared (non-stack) trap frame loses registers when a
preempted trap handler is resumed after another task trapped. Leaving EXL set
across a context switch masks interrupts machine-wide and wedges the idle loop.
Assuming write-1-to-clear on the emulator re-arms every pending line the moment
`eoi` writes, and the CPU livelocks in the tick handler. Dropping the
syscall-boundary IE hand-back leaves every never-blocking user task
unpreemptable, and a pure spin loop livelocks the machine: the threads app's
S2 spin worker ran past 25 million iterations while the task that would stop
it never woke, and the app never completed. Leaving the default
`FirstChanceException` mask on a headless run pauses the emulator at the first
user `ll`/`sc` — CoprocessorUnusable is in the default mask — and the boot
freezes right after the first loaded app traps, with one "First chance
exception" line and no guest handler ever running.

## Evidence
M1's gate runs `cargo xtask run psx` on the pinned emulator: with `-8mb` the probe
reports 8 MiB, and the same image run without `-8mb` reports 2 MiB (the mirrored
window aliases the 2 MiB step onto the base). The banner reaches the host console
through the debug port, both proven by the M0 spikes on the same pin. M2's gate
boots the scheduler on the pinned emulator: the exception vector takes a
root-counter-2 IRQ through `exc_dispatch`, the tick advances system time at
100 Hz (3500 ticks, monotone, in a 40 s run), and `[IRQGUARD]` stays silent;
the syscall edge is implemented but its first exercise is M3 — M2 has no user
space and kernel tasks do not syscall. The M0 spike5 transcript proved the same
vector, `rfe`, counter mode `0x25A` and the `I_STAT` calibration probe.

## Status
verified
