# TCP event-loop server — measured comparison

Parent document: `plans/tcp-event-loop-server.md`. Every figure here is a QEMU claim. There are no pass or fail thresholds; the numbers record both servers as measured.

## Context and commands

- Measurement commit for **both** trees: `13250949df1cf872922505f6b89889f0b4da3d92` (`M4: complete load diagnostics and mixed rates`). The server is selected only by `ROSX_LOAD_SERVER`; no source difference exists between the two measured trees.
- Host: Linux x86_64, 4 cores, Intel(R) Core(TM) i5-8500 CPU @ 3.00GHz.
- Acceleration: QEMU 10.2.1, explicit `ROSX_QEMU_ACCEL=tcg`, with `ROSX_QEMU_ICOUNT` unset. Every figure is TCG, not KVM or icount.
- Architecture: x86_64 only, as required by M4. Kernel: `target/rosx/release/rosx`; apps and ROM were built with `cargo xtask build x86_64` before the series.
- Command for every run: `env -u ROSX_QEMU_ICOUNT ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx ROSX_LOAD_REQUESTS=64 ROSX_LOAD_SERVER=<httpd|evhttpd> bash .claude/skills/xtask-verify/scripts/suite.sh <suite> cargo test -p tests-integration --test tcp_load -- --ignored --nocapture --test-threads=1`.
- The driver is `tests-integration/tests/tcp_load.rs`; `ab` is ApacheBench. `ab`’s Connect column measures slirp and is not used. Rates are requests/second; p50/p99 are milliseconds; each cell is median `[minimum–maximum]` over three runs.
- `Δ` is `(evhttpd median − httpd median) / httpd median × 100`; positive means evhttpd is higher. Failed counts and latency values are also shown where relevant. The 5% warning lines are comparison flags, not test failures.

## Run verdicts

| Suite | Server | Head | Exit | Seconds | Tree |
|---|---|---|---:|---:|---|
| `m4-final-httpd-r1` | `httpd` | `13250949df1c` | 0 | 703 | clean |
| `m4-final-httpd-r2` | `httpd` | `13250949df1c` | 0 | 701 | clean |
| `m4-final-httpd-r3` | `httpd` | `13250949df1c` | 0 | 730 | clean |
| `m4-final-evhttpd-r1` | `evhttpd` | `13250949df1c` | 0 | 635 | clean |
| `m4-final-evhttpd-r2` | `evhttpd` | `13250949df1c` | 0 | 639 | clean |
| `m4-final-evhttpd-r3` | `evhttpd` | `13250949df1c` | 0 | 638 | clean |

Each suite ran all seven `tcp_load` cases: 7 passed, 0 failed. The individual logs are `target/suite-logs/m4-final-<server>-r<1..3>.log`.

## Limit probe — `ab -n 40 -c {1,8} -s 120`

| Case | httpd req/s | evhttpd req/s | Δ req/s | httpd failed | evhttpd failed |
|---|---:|---:|---:|---:|---:|
| / `-c 1` | 13.64 [13.43–13.86] | 32.10 [31.88–32.13] | +135.3% | 0 [0–0] | 0 [0–0] |
| /file `-c 1` | 6.09 [6.03–6.18] | 7.45 [7.42–7.46] | +22.3% | 0 [0–0] | 0 [0–0] |
| / `-c 8` | 139.45 [110.39–143.30] | 189.27 [125.98–190.42] | +35.7% | 0 [0–0] | 0 [0–0] |
| /file `-c 8` | 7.90 [7.69–7.94] | 4.93 [4.71–6.87] | -37.6% | 0 [0–0] | 0 [0–1] |

Warnings:

WARNING: threshold exceeded: limit / -c 1, x86_64, +135.3% (limit 5%)
WARNING: threshold exceeded: limit /file -c 1, x86_64, +22.3% (limit 5%)
WARNING: threshold exceeded: limit / -c 8, x86_64, +35.7% (limit 5%)
WARNING: threshold exceeded: limit /file -c 8, x86_64, -37.6% (limit 5%)

## Matrix — `ROSX_LOAD_REQUESTS=64`, `ab -n 64 -c {1,4,8,16,32,64} -s 60`

The p50/p99 cells contain median `[minimum–maximum]` over the three runs. Failed counts are `ab` failed requests, not test failures.

| `-c` | Path | httpd req/s | evhttpd req/s | Δ req/s | httpd failed | evhttpd failed | httpd p50 / p99 ms | evhttpd p50 / p99 ms |
|---:|---|---:|---:|---:|---:|---:|---|---|
| 1 | `/` | 13.93 [13.90–13.99] | 33.66 [32.90–33.76] | +141.6% | 0 [0–0] | 0 [0–0] | p50 72.0 [72.0–72.0] / p99 192.0 [151.0–193.0] | p50 31.0 [31.0–31.0] / p99 168.0 [162.0–170.0] |
| 1 | `/file` | 6.13 [6.04–6.17] | 7.50 [7.44–7.59] | +22.3% | 0 [0–0] | 0 [0–0] | p50 165.0 [165.0–170.0] / p99 186.0 [186.0–191.0] | p50 133.0 [133.0–134.0] / p99 151.0 [150.0–153.0] |
| 4 | `/` | 55.11 [48.85–98.60] | 113.79 [106.38–126.40] | +106.5% | 0 [0–0] | 0 [0–0] | p50 58.0 [21.0–68.0] / p99 1100.0 [113.0–1126.0] | p50 22.0 [21.0–28.0] / p99 108.0 [38.0–118.0] |
| 4 | `/file` | 7.95 [7.83–8.01] | 5.10 [4.04–5.58] | -35.8% | 0 [0–0] | 0 [0–0] | p50 500.0 [495.0–506.0] / p99 515.0 [513.0–530.0] | p50 380.0 [377.0–385.0] / p99 6291.0 [6101.0–15847.0] |
| 8 | `/` | 174.97 [109.23–187.65] | 197.39 [191.02–198.52] | +12.8% | 0 [0–0] | 0 [0–0] | p50 35.0 [34.0–35.0] / p99 82.0 [78.0–117.0] | p50 36.0 [32.0–39.0] / p99 46.0 [41.0–47.0] |
| 8 | `/file` | 7.72 [7.68–7.80] | 5.19 [5.03–7.39] | -32.8% | 0 [0–0] | 0 [0–0] | p50 1017.0 [1014.0–1026.0] / p99 1045.0 [1043.0–2052.0] | p50 560.0 [523.0–565.0] / p99 6022.0 [6017.0–6259.0] |
| 16 | `/` | 10.64 [6.17–10.82] | 10.33 [10.12–10.80] | -2.9% | 0 [0–2] | 1 [0–2] | p50 78.0 [59.0–1226.0] / p99 5897.0 [5828.0–6121.0] | p50 47.0 [44.0–50.0] / p99 6180.0 [5883.0–6202.0] |
| 16 | `/file` | 5.91 [5.71–6.86] | 5.38 [5.14–5.95] | -9.0% | 1 [0–1] | 2 [2–7] | p50 2033.0 [2033.0–2099.0] / p99 5245.0 [3276.0–5367.0] | p50 884.0 [679.0–1138.0] / p99 6462.0 [6163.0–8350.0] |
| 32 | `/` | 3.28 [3.02–3.31] | 10.33 [10.28–10.34] | +214.9% | 4 [3–5] | 3 [3–3] | p50 5943.0 [5232.0–5978.0] / p99 18095.0 [18002.0–18206.0] | p50 44.0 [43.0–121.0] / p99 6174.0 [6172.0–6211.0] |
| 32 | `/file` | 3.21 [3.21–3.23] | 5.34 [5.20–6.22] | +66.4% | 2 [2–2] | 10 [2–21] | p50 5297.0 [5144.0–5358.0] / p99 19838.0 [19606.0–19838.0] | p50 2278.0 [1697.0–2458.0] / p99 11853.0 [10148.0–12151.0] |
| 64 | `/` | 1.95 [1.46–2.01] | 2.14 [2.13–2.14] | +9.7% | 13 [13–15] | 22 [18–23] | p50 26004.0 [23683.0–27935.0] / p99 32798.0 [31799.0–43913.0] | p50 6375.0 [6187.0–6379.0] / p99 29866.0 [29810.0–29981.0] |
| 64 | `/file` | 1.45 [1.17–1.46] | 1.82 [1.51–1.88] | +25.5% | 17 [14–17] | 28 [24–29] | p50 29062.0 [28895.0–29179.0] / p99 44162.0 [43867.0–54654.0] | p50 12389.0 [12289.0–18780.0] / p99 35062.0 [34017.0–42249.0] |

Warnings:

WARNING: threshold exceeded: matrix -c 1 /, x86_64, +141.6% (limit 5%)
WARNING: threshold exceeded: matrix -c 1 /file, x86_64, +22.3% (limit 5%)
WARNING: threshold exceeded: matrix -c 4 /, x86_64, +106.5% (limit 5%)
WARNING: threshold exceeded: matrix -c 4 /file, x86_64, -35.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 8 /, x86_64, +12.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 8 /file, x86_64, -32.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 16 /file, x86_64, -9.0% (limit 5%)
WARNING: threshold exceeded: matrix -c 32 /, x86_64, +214.9% (limit 5%)
WARNING: threshold exceeded: matrix -c 32 /file, x86_64, +66.4% (limit 5%)
WARNING: threshold exceeded: matrix -c 64 /, x86_64, +9.7% (limit 5%)
WARNING: threshold exceeded: matrix -c 64 /file, x86_64, +25.5% (limit 5%)

## Stall — silent connections followed by `ab -n 40 -c 1 -s 30`

| Held silent connections | httpd req/s | evhttpd req/s | Δ req/s | httpd failed | evhttpd failed | httpd elapsed s | evhttpd elapsed s |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 14.54 [14.20–14.80] | 33.44 [32.68–35.32] | +130.0% | 0 [0–0] | 0 [0–0] | 2.80 [2.70–2.80] | 1.20 [1.10–1.20] |
| 4 | 8.10 [8.09–8.14] | 34.88 [34.71–36.22] | +330.6% | 0 [0–0] | 0 [0–0] | 4.90 [4.90–4.90] | 1.20 [1.10–1.20] |
| 16 | 1.57 [1.35–1.57] | 35.07 [35.02–36.06] | +2133.8% | 0 [0–0] | 0 [0–0] | 25.50 [25.50–29.60] | 1.10 [1.10–1.10] |

Warnings:

WARNING: threshold exceeded: stall K=1, x86_64, +130.0% (limit 5%)
WARNING: threshold exceeded: stall K=4, x86_64, +330.6% (limit 5%)
WARNING: threshold exceeded: stall K=16, x86_64, +2133.8% (limit 5%)

## Mixed `/` and `/file` load — `ab -n 40 -c 1` plus a file-loop client

| Measurement | httpd | evhttpd | Δ |
|---|---:|---:|---:|
| root `ab` req/s | 7.38 [7.27–7.38] | 20.38 [20.27–21.79] | +176.2% |
| file-loop req/s | 7.39 [7.11–7.40] | 6.42 [6.39–6.44] | -13.1% |
| file-loop p50 ms | 126.4 [125.3–130.5] | 144.8 [143.3–145.3] | +14.6% |
| file-loop p99 ms | 254.8 [253.1–260.0] | 282.0 [274.7–282.5] | +10.7% |
| file-loop completed | 41 [40–41] | 13 [12–13] | — |
| file-loop failed | 0 [0–0] | 0 [0–0] | — |

Warnings:

WARNING: threshold exceeded: mixed root req/s, x86_64, +176.2% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s, x86_64, -13.1% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms, x86_64, +14.6% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms, x86_64, +10.7% (limit 5%)

## Other cases

| Case | httpd | evhttpd | Δ |
|---|---:|---:|---:|
| 40 half-close requests, elapsed s | 2.08 [2.07–2.17] | 0.51 [0.51–0.58] | -75.2% |
| Free-memory delta with 4 held connections, KiB | 72 [72–72] | 48 [48–48] | -33.3% |
| `/file` body versus host `cat` ELF | 70048 bytes, identical in 3/3 | 70048 bytes, identical in 3/3 | 0% |

Warnings:

WARNING: threshold exceeded: client-closes-first elapsed, x86_64, -75.2% (limit 5%)
WARNING: threshold exceeded: memory delta, x86_64, -33.3% (limit 5%)

Both servers answered all 40 half-close requests with status 200, with zero timeouts and zero failures in every run. Memory idle/held values were 127042/126970 KiB for `httpd` and 127031/126983 KiB for `evhttpd` in every run.

## Console diagnostics

Every `ab` cell was scanned after its request. Across the three runs, each server scanned 60 cells: 12 limit-probe, 36 matrix, 3 mixed and 9 stall cells. Every cell reported **0 `segment ... not sent` lines and 0 `Congested` lines**; no scan was missing.

## Reading

- `evhttpd` improves the root route substantially in the limit probe, matrix and stall cases. The largest stall improvement is at K=16, where both servers complete all 40 requests with zero failures but `evhttpd` has a much higher median rate.
- The `/file` route is not uniformly faster. In the matrix, `evhttpd` is slower at `-c 4` and `-c 8`; at `-c 16` the root rates are close and both file rates are lower. At high concurrency the failure counts are substantial and differ between servers; this document does not assign a cause to those failures.
- The mixed case shows the blocking-VFS trade-off: the file-loop rate and latency are worse for `evhttpd` while the root `ab` rate is higher. No mixed request failed or timed out.
- **Non-blocking VFS trigger:** the silent-connection stall case alone does not meet the trigger, because `evhttpd` answers every request. The mixed `/` + `/file` case is the relevant measurement and does meet the performance-stall trigger: blocking file reads coincide with a lower file-loop rate and higher p50/p99 than the serial baseline. This is a performance observation, not a correctness failure; the todo remains the correct follow-up.

## Reproduction

Use the command in “Context and commands” with each suite name in the run-verdict table. The results document is committed after the measurements; its own commit is not the measurement commit.
