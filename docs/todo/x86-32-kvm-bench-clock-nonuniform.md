---
priority: normal
date: 2026-12-11
trigger: x86_32 benchmarks under KVM are needed, or any x86_32 KVM run's timing looks quantized
---

# x86_32 bench timing under KVM: the guest clock is non-uniform

`qemu-system-i386 -cpu 486 -accel kvm` boots and benches the 486-floor kernel (M5 of `plans/measurement-harness.md`, two A/A boots, records in `target/m5-32/`), but every elapsed-based number is unusable: 33 of 46 rows differ by more than 3 % between two boots of the same kernel, the worst by 11900 %, and the pure-user controls drift up to 650 % — the A/B judge's control check declares both windows invalid.

**Symptom.** `Syscall::now()` (the tick-driven `SYSTEM_TIME_MS`) jumps by hundreds of milliseconds between adjacent reads, and every elapsed-based number inherits it:

- Calibration collapse: run 2's `calibrate` returned **64 iterations** for `alloc size=24` — the first calibration window measured ≥ 800 ms — while the three measurement reps of the identical batch then measured 0 ms. Run 1 returned 7680 or 2560 where the same rows take 122 K–2 M iterations on x86_64. `elapsed_ms=0` rows turn into absurd rates (7 680 000 ops/s for a 7680-iteration batch; 64 000 ops/s for the 64-iteration one).
- The same batch, different reps: run 1's 7680-iteration `alloc size=32` windows measured 0, 10, 420, 430 and 440 ms across calibration, warm-up and measurement reps; healthy rows swing too (`alloc size=16`, 1 382 400 iterations: 940 / 1370 / 1360 ms).

**Suspected cause.** Non-uniform tick delivery to the guest under KVM on the x86_32 timer path — the non-APIC PIT channel-0 fallback described in `docs/rationale/pit-lapic-calibration.md` (x86_32 has no LAPIC tick; the kernel reprograms channel 0 after calibration). Ticks arriving in bursts or stalling would inflate or freeze `SYSTEM_TIME_MS` exactly as measured. Unverified: the calibration itself was not instrumented here.

**Workaround, proven.** TCG boots and benches the same kernel healthily (~4 min, no `elapsed_ms=0`, windows ~1000 ms, `target/m5-32/tcg-sanity.txt`); icount is the M4 determinism authority and is TCG-only by construction. Until the clock path is fixed, x86_32 measurement runs use `ROSX_QEMU_ACCEL=tcg` (optionally `ROSX_QEMU_ICOUNT=1`); `cargo xtask bench-ab --arch x86_32` enforces this by refusing any accelerator but tcg.