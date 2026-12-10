# LAPIC tick calibration against the PIT channel-0 read-back

## Why this is hard

`calibrate_ticks_per_ms` times the LAPIC down-count against a known clock.
The previous version used the channel-2 gate/speaker line (port 0x61 bit 5,
the trick Linux's early calibration uses): it raised no gate and worked only
because QEMU's TCG PIT boots the gate high and updates its channel live.
Under `-accel kvm` the in-kernel PIT boots the gate low and updates channel 2
in coarse steps, so the wait loops measured a static line or a racing window:
the measured ticks-per-ms swung between 18 M and 35 M (TCG: 0.54 M), the
LAPIC periodic tick armed hundreds of times late, and every timed guest wait
took ~3 s — boot ran 34 s and the harness lost keystrokes to its own retry
loop. Raising the gate explicitly fixed the boot stalls only halfway; the
window stayed unstable, so the calibration was moved off channel 2 entirely.

## Invariants relied on

- Channel 0 is free on x86_64: the LAPIC timer replaces the legacy tick, and
  `set_frequency_to_100hz` (the non-APIC fallback) reprograms channel 0 after
  calibration and is not on this path.
- The read-back latch (command `0x00`) plus two reads of 0x40 observe the
  counter exactly under both TCG's PIT and kvm_pit; the window is bounded by
  `PIT_WINDOW_COUNTS` (2 ms) so one 16-bit wrap can only be crossed once and
  `wrapping_sub` recovers the elapsed count.

## What breaks if changed

Programming a latch order other than command → latch → latch reads makes the
count read live data instead of a snapshot. Shortening the window below a few
thousand counts costs resolution; removing the calibration re-introduces a
hard-coded bus frequency that is wrong on a different LAPIC bus speed.

## Evidence

PR #216 Review round 2 KVM A/B (`plans/static-dispatch-platform-impl.md`):
before the fix the KVM boot stream shows ~2.8–4.7 s stalls at every `[INIT]`
step and `bench_baseline` fails under `-accel kvm`; after it the calibrated
ticks-per-ms agree between accelerators (KVM 527 696 vs TCG 514 587, ±2.5 %)
and `bench_baseline` boots, types and records under KVM. Launch records:
`xtask/tcgprof/` shim with `ROSX_QEMU_ACCEL=kvm`.

## Status

verified under QEMU 10.2.1 TCG and KVM; unverified on hardware.
