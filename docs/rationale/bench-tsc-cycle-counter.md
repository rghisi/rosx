# The bench app's TSC cycle counter

## Why this is hard

The bench sweep's default clock is the kernel tick (`Syscall::now`, a 10 ms
grid), which forces 800 ms windows and a ~9-minute icount judge. Under QEMU
`-icount shift=0,sleep=off` the x86 cycle counter advances with the virtual
clock at one tick per counted guest instruction, so measuring windows with
`rdtsc` shrinks them to 100–150 ms of deterministic virtual time. `rdtsc` is an
instruction the Rust standard library exposes only as `unsafe` (pinned
nightly-2026-10-03, `core_arch::x86::rdtsc`), it executes in ring 3 without a
CPUID gate check, and its meaning depends on the QEMU execution mode: under
KVM or plain TCG it is host time, which no verdict may trust.

## Invariants relied on

- The harness selects this clock only under `-icount shift=0,sleep=off`
  (`bench --clock tsc` is sent only when `ROSX_QEMU_ICOUNT=1`); on any other
  run the tick clock stays the only clock, so a host-time TSC can never reach
  a record the judge compares.
- The counter is read as a bare delta around a loop and converted to integer
  milliseconds by rounding; the M0 spike measured the TSC against the tick
  clock in four windows (`plans/bench-ab-wall-time-impl.md`, M0 §3): the
  deltas agree within one tick step and the across-boot spread is 0.0007 %,
  four orders below the tick clock's own residual.
- The kernel and the syscall ABI are untouched: the counter is read in the
  user-space bench app, and `Syscall::now` remains the kernel's only clock.
- The windows are 100–150 ms, not the 30–50 ms of the plan's first draft:
  the record stores integer milliseconds, and a 1 ms rounding bin is 2–3 %
  of a 30 ms window but 0.7–1 % of 150 ms — the measured across-boot
  residual and the judge's floors both track the bin width
  (`docs/decisions/bench-ab-icount-uses-the-tsc-clock.md`).

## What breaks if changed

Reading the clock on KVM or plain TCG would compare host-time windows and
every verdict would carry host noise. Removing the rounding to integer
milliseconds would change the record's `elapsed_ms` semantics and the
judge's bit-identity column. Changing the conversion factor assumes the
one-tick-per-instruction relation stops holding, which a QEMU version change
would silently invalidate; the M3 viability gate re-measures it.

## Evidence

M0 TSC spike (two boots, four windows, QEMU 10.2.1): `tsc_delta/1e6` lands
within one tick step of `tick_delta_ms` in 4/4 windows; ring-3 execution
printed without trapping; `_rdtsc` declared `pub unsafe fn` in the pinned
toolchain source. M3 (`plans/bench-ab-wall-time-impl.md`): at 100/150 ms
windows two icount boots of the same kernel read 41/46 rows bit-identical
with every residual ≤0.6 % against 1.2–1.3 % floors, and the 300-iteration
spin kernel is flagged on the same 34 rows it flags under the tick clock.

## Status

verified under QEMU 10.2.1 TCG with icount; unverified on hardware.
