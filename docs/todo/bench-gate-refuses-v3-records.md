---
priority: normal
date: 2026-12-11
trigger: the first `bench_baseline` gate run (no `BENCH_RECORD=1`) on any host after the v6 record header lands
---

# The bench gate refuses the committed v3 records until a host records a fresh baseline

`benchmarks/` holds three v3 records from November 2026. The v6 header added `accel`, `icount` and `arch` to the comparable context set, and `context_mismatches` reports a missing key as a mismatch — so the compare stage of `bench_history_gate` refuses all three as a baseline ("cannot compare against … with a different environment") and the gate fails by default on every host until someone records a fresh baseline there.

**This is the designed behaviour, not a bug:** a v3 record does not state its accelerator, its icount mode or its arch, and the plan's whole premise is that those change the numbers. But it is a workflow break nobody has hit yet: CI never runs the bench gate (the test is `#[ignore]`d), so the first encounter is a human running the gate on a new host or a new record format.

**Resolution when the trigger fires:** run `BENCH_RECORD=1` once on the host (`ROSX_QEMU_ACCEL=kvm cargo test -p tests-integration --test bench_baseline -- --ignored --test-threads=1` with `BENCH_RECORD=1`), then re-run the gate against the fresh record. If the old v3 history matters, move it out of `benchmarks/` (as the measurement-harness plan did with `target/m2-aa/`, `target/m3-ab/`, `target/m4-icount/`, `target/m5-32/`) or leave it — `latest_record` picks by filename, so the v3 files sort before any 2026-12 record and stop being selected after one fresh record exists.
