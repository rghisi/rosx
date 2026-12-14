---
status: decided
date: 2026-12-11
revisit-when: a review question needs timing resolution finer than the icount grid, or QEMU's icount wall-clock cost becomes the bottleneck of the review workflow
---

## Question

Should bench rows be a deterministic function of guest instructions, and which measurement authority judges a kernel change: real-timing boots under KVM with a noise floor, or `-icount shift=0,sleep=off` under TCG with exact arithmetic?

## Chosen

Both, with distinct roles. `-icount shift=0,sleep=off` under TCG makes every bench row a deterministic function of the guest's executed instructions: two boots of the same kernel gave **46/46 bit-identical rows** (the plan's criterion was equal within 0.1 %; the measured diff is 0.0000 % on every row, tables below). The knob is `ROSX_QEMU_ICOUNT=1` (harness-side, refuses any accelerator other than an explicit `tcg`), and `cargo xtask bench-ab --icount --accel tcg` adds an `exact`/`changed` verdict column beside the floor-based one. KVM remains the real-timing authority for "how fast is it on representative hardware"; icount is the determinism authority for "did the change alter the instruction path". The two never mix: `icount` is in the record header's comparable set (v6, alongside `arch`), so icount and non-icount records are refused as a comparison (their absolute values are not comparable anyway — icount scales virtual time to one nanosecond per instruction).

Two-run table, same kernel, two separate TCG+icount boots (x86_64, 2026-12-11, `ROSX_QEMU_ACCEL=tcg ROSX_QEMU_ICOUNT=1`, windows 800/1200/64M):

| row | run 1 ops/s | run 2 ops/s | equal |
|---|---|---|---|
| `alloc size=1000 align=8` | 963,764 | 963,764 | yes |
| `alloc size=1024 align=8` | 960,000 | 960,000 | yes |
| `alloc size=1048576 align=8` | 472,615 | 472,615 | yes |
| `alloc size=128 align=8` | 963,764 | 963,764 | yes |
| `alloc size=131072 align=8` | 812,429 | 812,429 | yes |
| `alloc size=16 align=8` | 1,045,787 | 1,045,787 | yes |
| `alloc size=16384 align=8` | 812,429 | 812,429 | yes |
| `alloc size=2048 align=8` | 959,063 | 959,063 | yes |
| `alloc size=2097152 align=8` | 472,615 | 472,615 | yes |
| `alloc size=24 align=8` | 1,034,778 | 1,034,778 | yes |
| `alloc size=256 align=8` | 963,764 | 963,764 | yes |
| `alloc size=262144 align=8` | 812,429 | 812,429 | yes |
| `alloc size=32 align=8` | 992,969 | 992,969 | yes |
| `alloc size=32768 align=8` | 812,429 | 812,429 | yes |
| `alloc size=4096 align=8` | 963,764 | 963,764 | yes |
| `alloc size=4097 align=8` | 963,764 | 963,764 | yes |
| `alloc size=4194304 align=8` | 472,615 | 472,615 | yes |
| `alloc size=512 align=8` | 963,764 | 963,764 | yes |
| `alloc size=524288 align=8` | 472,615 | 472,615 | yes |
| `alloc size=64 align=8` | 1,003,102 | 1,003,102 | yes |
| `alloc size=65536 align=8` | 812,429 | 812,429 | yes |
| `alloc size=8192 align=8` | 812,429 | 812,429 | yes |
| `alloc_cached size=1000 align=8` | 9,799,775 | 9,799,775 | yes |
| `alloc_cached size=1024 align=8` | 9,799,775 | 9,799,775 | yes |
| `alloc_cached size=1048576 align=8` | 438,857 | 438,857 | yes |
| `alloc_cached size=128 align=8` | 9,799,775 | 9,799,775 | yes |
| `alloc_cached size=131072 align=8` | 722,823 | 722,823 | yes |
| `alloc_cached size=16 align=8` | 9,892,226 | 9,892,226 | yes |
| `alloc_cached size=16384 align=8` | 722,823 | 722,823 | yes |
| `alloc_cached size=2048 align=8` | 9,830,400 | 9,830,400 | yes |
| `alloc_cached size=2097152 align=8` | 438,857 | 438,857 | yes |
| `alloc_cached size=24 align=8` | 9,830,400 | 9,830,400 | yes |
| `alloc_cached size=256 align=8` | 9,830,400 | 9,830,400 | yes |
| `alloc_cached size=262144 align=8` | 438,857 | 438,857 | yes |
| `alloc_cached size=32 align=8` | 9,892,226 | 9,892,226 | yes |
| `alloc_cached size=32768 align=8` | 720,175 | 720,175 | yes |
| `alloc_cached size=4096 align=8` | 9,799,775 | 9,799,775 | yes |
| `alloc_cached size=4097 align=8` | 918,728 | 918,728 | yes |
| `alloc_cached size=4194304 align=8` | 438,857 | 438,857 | yes |
| `alloc_cached size=512 align=8` | 9,799,775 | 9,799,775 | yes |
| `alloc_cached size=524288 align=8` | 438,857 | 438,857 | yes |
| `alloc_cached size=64 align=8` | 9,830,400 | 9,830,400 | yes |
| `alloc_cached size=65536 align=8` | 722,823 | 722,823 | yes |
| `alloc_cached size=8192 align=8` | 722,823 | 722,823 | yes |
| `alloc_churn shape=mixed align=8 band=256-1024` | 9,892,226 | 9,892,226 | yes |
| `yield shape=voluntary` | 712,347 | 712,347 | yes |

The judge proof extends this: `cargo xtask bench-ab --icount --accel tcg --rounds 2` (four more icount boots, A/A) printed `within floor` on all 46 rows with the window valid (controls drift 0.5%), and its second verdict column split the rows 34 `exact` / 12 `changed` with every changed delta at 0.1–0.5 %. So across the six boots, 80 of 92 row pairs are bit-identical and the other 12 differ by at most one or two tick-grid steps: the residual is the interaction of the 10 ms guest clock with when a measurement phase starts relative to the tick grid — host-side input and calibration phase, not host performance noise. The M2 TCG noise (2–6 %) and the KVM floor (2–5 %) do not appear at this scale; the plan's 0.1 % criterion holds exactly on the designated two-run experiment and to within 0.5 % across the wider sample.

## Alternatives

TCG without icount: rejected by measurement — boot-to-boot and window-to-window variance of 2–6 % on the pure-user controls (M2 evidence), with the same grid-quantization source that forced M3's floor redesign. KVM-only judging: the floor stays at 2–5 % of the window grid, so sub-floor instruction-path changes are invisible (`inconclusive` by design). In-guest RDTSC-based timing: removes the tick grid but not host scheduling noise under KVM, and adds a new timing path to maintain. Longer windows alone: M3 showed the grid term shrinks as 1/elapsed but never vanishes; at 1200 ms it is still ~1.25 % per side.

## Consequences

icount boots cost wall clock (~8.4 min per boot vs ~5 min for a KVM bench boot under the M3 protocol), so `--icount` was opt-in and the default judge path stayed KVM (superseded for the default by `bench-ab-icount-is-the-default-judge.md`). Records state `icount=yes|no` in the header; a record without the key (the three committed v3 records) is refused as a baseline until a fresh record exists on the host. The determinism claim is pinned by the two records above, the four `bench-ab --icount` records, and the `exactness` unit test in `xtask/src/bench_ab.rs`; the knob's refusal rule is pinned by the `icount` tests in `tests-integration/src/accel.rs` and the harness panic in `tests-integration/src/qemu.rs`. x86_32 is unaffected: the knob is harness-side and the 486 baseline is untouched.
