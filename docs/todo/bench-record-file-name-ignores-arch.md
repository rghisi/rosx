---
priority: low
date: 2026-12-13
trigger: bench records from two arches share one directory and the file name has to tell them apart, or a record tool starts reading file names instead of the header
---

# Bench record file names hardcode the x86_64 prefix

`tests-integration/src/bench_history.rs` names every record `bench-x86_64-<timestamp>.txt` (`RECORD_PREFIX`), whatever `ROSX_ARCH` ran. The record *content* carries the truth (`# arch=x86_32` in the v6 header, part of the comparable set), so `cargo xtask bench-ab --arch x86_32` and its name-set-difference detection work unchanged — noticed while adding `--arch x86_32` in `plans/release-profile-size-ab-impl.md` M1.

The trap: a directory holding records from both arches shows every file as `bench-x86_64-*`, and any tool that reads arch from the file name instead of the header mislabels x86_32 records.

Fix when triggered: derive the prefix from `Arch::current()` in `record_filename` (and keep `latest_record`'s filter consistent, or drop the filter in favour of the header), and check what reads `benchmarks/` history first.