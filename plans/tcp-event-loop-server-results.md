# TCP event-loop server — measured comparison

Parent document: `plans/tcp-event-loop-server.md`. Every figure here is a QEMU claim. There are no pass or fail thresholds; the numbers record both servers as measured.

## Context and commands

- Measurement commit for **both** trees: `76edaf52a2cc3984fb3cdf5cfe07646413bbf0a1`. These are historical pre-merge measurements. The later `origin/main` merge at `b00ea5670cb8eb10209fe919b651431feadef1a7` is a separate code head; the figures were not rerun on that merged head and are not merged-head performance evidence. Only `ROSX_LOAD_SERVER` differs between the two measured trees.
- Host: Linux x86_64, 4 cores, Intel(R) Core(TM) i5-8500 CPU @ 3.00GHz.
- Acceleration: QEMU 10.2.1, explicit `ROSX_QEMU_ACCEL=tcg`, with `ROSX_QEMU_ICOUNT` unset. Every figure is TCG, not KVM or icount.
- Architecture: x86_64 only, as required by M4. Kernel: `target/rosx/release/rosx`; apps and ROM were built with `cargo xtask build x86_64` before the series.
- Command for every run: `env -u ROSX_QEMU_ICOUNT ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx ROSX_LOAD_REQUESTS=64 ROSX_LOAD_SERVER=<httpd|evhttpd> bash .claude/skills/xtask-verify/scripts/suite.sh <suite> cargo test -p tests-integration --test tcp_load -- --ignored --nocapture --test-threads=1`.
- The driver is `tests-integration/tests/tcp_load.rs`; `ab` is ApacheBench. `ab`’s Connect column measures slirp and is not used. Rates are requests/second; p50/p99 are milliseconds; each cell is median `[minimum–maximum]` over the available summaries. A `2/3 summaries` cell has one aborted `ab` run; `n/a` means no comparable three-run median.
- `Δ` is `(evhttpd median − httpd median) / httpd median × 100`; positive means evhttpd is higher. Failed counts and latency values are also shown where relevant. The 5% warning lines are comparison flags, not test failures.

## Run verdicts

| Suite | Server | Head | Exit | Seconds | Tree |
|---|---|---|---:|---:|---|
| `m4-review-httpd-r1` | `httpd` | `76edaf52a2cc` | 0 | 722 | clean |
| `m4-review-httpd-r2` | `httpd` | `76edaf52a2cc` | 0 | 704 | clean |
| `m4-review-httpd-r3` | `httpd` | `76edaf52a2cc` | 0 | 798 | clean |
| `m4-review-evhttpd-r1` | `evhttpd` | `76edaf52a2cc` | 0 | 637 | clean |
| `m4-review-evhttpd-r2` | `evhttpd` | `76edaf52a2cc` | 0 | 633 | clean |
| `m4-review-evhttpd-r3` | `evhttpd` | `76edaf52a2cc` | 0 | 699 | clean |

Each suite ran all seven `tcp_load` cases: 7 passed, 0 failed. The individual logs are `target/suite-logs/m4-review-<server>-r<1..3>.log`. Two `ab` invocations timed out without a summary; they are recorded below as aborted cells, not hidden by the suite exit status.

## Limit probe — `ab -n 40 -c {1,8} -s 120`

| Case | httpd req/s | evhttpd req/s | Δ req/s | httpd failed | evhttpd failed |
|---|---:|---:|---:|---:|---:|
| / `-c 1` | 13.63 [13.61–13.63] | 32.23 [31.86–32.30] | +136.5% | 0 [0–0] | 0 [0–0] |
| /file `-c 1` | 6.03 [5.91–6.14] | 7.49 [7.46–7.50] | +24.2% | 0 [0–0] | 0 [0–0] |
| / `-c 8` | 130.90 [104.94–134.61] | 183.52 [174.08–187.91] | +40.2% | 0 [0–0] | 0 [0–0] |
| /file `-c 8` | 7.67 [7.63–7.76] | 4.10 [4.02–4.38] | -46.5% | 0 [0–0] | 0 [0–0] |

Warnings:

WARNING: threshold exceeded: limit / -c 1, x86_64, +136.5% (limit 5%)
WARNING: threshold exceeded: limit /file -c 1, x86_64, +24.2% (limit 5%)
WARNING: threshold exceeded: limit / -c 8, x86_64, +40.2% (limit 5%)
WARNING: threshold exceeded: limit /file -c 8, x86_64, -46.5% (limit 5%)

## Matrix — `ROSX_LOAD_REQUESTS=64`, `ab -n 64 -c {1,4,8,16,32,64} -s 60`

The p50/p99 cells contain median `[minimum–maximum]` over available summaries. Failed counts are `ab` failed requests, not test failures.

| `-c` | Path | httpd req/s | evhttpd req/s | Δ req/s | httpd failed | evhttpd failed | httpd p50 / p99 ms | evhttpd p50 / p99 ms |
|---:|---|---:|---:|---:|---:|---:|---|---|
| 1 | `/` | 13.88 [12.10–13.90] | 33.67 [33.45–33.76] | +142.6% | 0 [0–0] | 0 [0–0] | p50 72.0 [72.0–72.0] / p99 200.0 [184.0–201.0] | p50 31.0 [31.0–31.0] / p99 170.0 [168.0–170.0] |
| 1 | `/file` | 6.06 [5.27–6.18] | 7.53 [7.46–7.54] | +24.3% | 0 [0–0] | 0 [0–0] | p50 171.0 [165.0–172.0] / p99 222.0 [188.0–554.0] | p50 133.0 [133.0–134.0] / p99 151.0 [140.0–152.0] |
| 4 | `/` | 84.57 [75.86–101.46] | 140.23 [97.13–156.66] | +65.8% | 0 [0–0] | 0 [0–0] | p50 22.0 [22.0–23.0] / p99 114.0 [99.0–160.0] | p50 21.0 [20.0–31.0] / p99 63.0 [45.0–119.0] |
| 4 | `/file` | 7.69 [7.60–7.90] | 7.39 [6.27–8.02] | -3.9% | 0 [0–0] | 0 [0–0] | p50 512.0 [500.0–521.0] / p99 1521.0 [555.0–1542.0] | p50 379.0 [375.0–411.0] / p99 6017.0 [1559.0–6031.0] |
| 8 | `/` | 187.04 [52.82–213.85] | 199.01 [192.65–204.09] | +6.4% | 0 [0–0] | 0 [0–0] | p50 35.0 [34.0–136.0] / p99 78.0 [48.0–161.0] | p50 36.0 [36.0–37.0] / p99 49.0 [46.0–59.0] |
| 8 | `/file` | 7.57 [5.94–7.80] | 5.47 [4.88–5.81] | -27.7% | 0 [0–0] | 0 [0–0] | p50 1036.0 [1014.0–1316.0] / p99 2027.0 [1063.0–2335.0] | p50 569.0 [565.0–588.0] / p99 6195.0 [6162.0–6232.0] |
| 16 | `/` | 10.57 [8.40–55.17] | 10.79 [10.74–10.86] | +2.1% | 0 [0–2] | 0 [0–0] | p50 48.0 [43.0–99.0] / p99 5928.0 [1068.0–5946.0] | p50 48.0 [44.0–53.0] / p99 5847.0 [5815.0–5867.0] |
| 16 | `/file` | 6.73 [4.61–6.81] | 5.44 [5.42–5.53] | -19.2% | 0 [0–2] | 0 [0–7] | p50 2108.0 [2036.0–2187.0] / p99 3318.0 [3236.0–8038.0] | p50 836.0 [759.0–1061.0] / p99 8420.0 [6448.0–8808.0] |
| 32 | `/` | 8.55 [3.32–8.61] | 10.27 [10.27–10.31] | +20.1% | 2 [1–4] | 4 [2–4] | p50 3372.0 [2038.0–5904.0] / p99 6907.0 [5998.0–18135.0] | p50 41.0 [35.0–41.0] / p99 6206.0 [6182.0–6208.0] |
| 32 | `/file` | 3.21 [2.06–3.22] | 4.64 [4.46–4.82] (2/3 summaries) | n/a | 4 [3–6] | 4.5 [3–6] (2/3 summaries) | p50 7039.0 [6139.0–9051.0] / p99 19752.0 [19748.0–30992.0] | p50 2053.0 [1703.0–2403.0] (2/3 summaries) / p99 11404.0 [10746.0–12062.0] (2/3 summaries) |
| 64 | `/` | 2.01 [1.51–2.01] | 2.12 [2.12–2.13] | +5.5% | 13 [13–14] | 22 [18–24] | p50 25813.0 [15945.0–25989.0] / p99 31817.0 [31731.0–42260.0] | p50 6413.0 [6190.0–6414.0] / p99 30103.0 [30051.0–30197.0] |
| 64 | `/file` | 1.34 [1.28–1.41] (2/3 summaries) | 1.92 [1.87–1.97] | n/a | 17.5 [17–18] (2/3 summaries) | 25 [25–27] | p50 29734.5 [29224.0–30245.0] (2/3 summaries) / p99 47527.0 [45327.0–49727.0] (2/3 summaries) | p50 12355.0 [12320.0–12376.0] / p99 33188.0 [32406.0–34222.0] |

Warnings:

WARNING: threshold exceeded: matrix -c 1 /, x86_64, +142.6% (limit 5%)
WARNING: threshold exceeded: matrix -c 1 /file, x86_64, +24.3% (limit 5%)
WARNING: threshold exceeded: matrix -c 4 /, x86_64, +65.8% (limit 5%)
WARNING: threshold exceeded: matrix -c 8 /, x86_64, +6.4% (limit 5%)
WARNING: threshold exceeded: matrix -c 8 /file, x86_64, -27.7% (limit 5%)
WARNING: threshold exceeded: matrix -c 16 /file, x86_64, -19.2% (limit 5%)
WARNING: threshold exceeded: matrix -c 32 /, x86_64, +20.1% (limit 5%)
WARNING: threshold exceeded: matrix -c 64 /, x86_64, +5.5% (limit 5%)

Aborted matrix cells: `m4-review-evhttpd-r3`, `-c 32 /file` timed out after 79.0 s with no `ab` summary; `m4-review-httpd-r3`, `-c 64 /file` timed out after 152.3 s with no `ab` summary. Their console scans still reported zero segment and Congested diagnostics.

## Stall — silent connections followed by `ab -n 40 -c 1 -s 30`

| Held silent connections | httpd req/s | evhttpd req/s | Δ req/s | httpd failed | evhttpd failed | httpd elapsed s | evhttpd elapsed s |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 14.25 [14.18–14.27] | 35.75 [32.94–35.75] | +150.9% | 0 [0–0] | 0 [0–0] | 2.80 [2.80–2.80] | 1.10 [1.10–1.20] |
| 4 | 8.07 [8.07–8.10] | 36.21 [35.57–36.27] | +348.7% | 0 [0–0] | 0 [0–0] | 5.00 [4.90–5.00] | 1.10 [1.10–1.10] |
| 16 | 1.35 [1.35–1.40] | 35.11 [33.81–36.04] | +2500.7% | 0 [0–0] | 0 [0–0] | 29.60 [28.60–29.60] | 1.10 [1.10–1.20] |

Warnings:

WARNING: threshold exceeded: stall K=1, x86_64, +150.9% (limit 5%)
WARNING: threshold exceeded: stall K=4, x86_64, +348.7% (limit 5%)
WARNING: threshold exceeded: stall K=16, x86_64, +2500.7% (limit 5%)

## Mixed `/` and `/file` load — `ab -n 40 -c 1` plus a file-loop client

| Measurement | httpd | evhttpd | Δ |
|---|---:|---:|---:|
| root `ab` req/s | 7.21 [6.82–7.81] | 20.72 [20.49–21.15] | +187.4% |
| file-loop req/s | 7.23 [6.68–7.63] | 6.57 [6.41–6.75] | -9.1% |
| file-loop p50 ms | 127.4 [124.5–130.4] | 146.3 [144.6–147.2] | +14.8% |
| file-loop p99 ms | 253.9 [253.3–261.3] | 233.8 [189.2–285.4] | -7.9% |
| file-loop completed | 40 [40–41] | 13 [13–13] | — |
| file-loop failed | 0 [0–0] | 0 [0–0] | — |

Warnings:

WARNING: threshold exceeded: mixed root req/s, x86_64, +187.4% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s, x86_64, -9.1% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms, x86_64, +14.8% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms, x86_64, -7.9% (limit 5%)

## Other cases

| Case | httpd | evhttpd | Δ |
|---|---:|---:|---:|
| 40 half-close requests, elapsed s | 2.17 [2.06–2.17] | 0.52 [0.51–0.54] | -76.0% |
| Free-memory delta with 4 held connections, KiB | 72 [72–72] | 48 [48–48] | -33.3% |
| `/file` body versus host `cat` ELF | 70048 bytes, identical in 3/3 | 70048 bytes, identical in 3/3 | 0% |

Warnings:

WARNING: threshold exceeded: client-closes-first elapsed, x86_64, -76.0% (limit 5%)
WARNING: threshold exceeded: memory delta, x86_64, -33.3% (limit 5%)

Both servers answered all 40 half-close requests with status 200, with zero timeouts and zero failures in every run. Memory idle/held values were 127042/126970 KiB for `httpd` and 127031/126983 KiB for `evhttpd` in every run.

## Console diagnostics

Every `ab` cell was scanned after its request. Across the three runs, each server scanned 60 cells: 12 limit-probe, 36 matrix, 3 mixed and 9 stall cells. Every cell reported **0 `segment ... not sent` lines and 0 `Congested` lines**; no scan was missing.

## Reading

- `evhttpd` improves the root route substantially in the limit probe, matrix and stall cases. The largest stall improvement is at K=16, where both servers complete all 40 requests with zero failures but `evhttpd` has a much higher median rate.
- The `/file` route is not uniformly faster. In the matrix, `evhttpd` is slower at `-c 8` and `-c 16`; at `-c 4` the median difference is small. At high concurrency the failure counts are substantial and differ between servers; this document does not assign a cause to those failures.
- Two matrix `ab` invocations timed out without a summary, as named above. Their presence is a measurement result, not a hidden pass or a reason to discard the run.
- The mixed case shows the blocking-VFS trade-off: the file-loop rate and p50 are worse for `evhttpd` while the root `ab` rate is higher; p99 is lower in this series. No mixed request failed or timed out.
- **Non-blocking VFS trigger:** the silent-connection stall case alone does not meet the trigger, because `evhttpd` answers every request. The mixed `/` + `/file` case meets the performance-stall trigger in the median/throughput sense: blocking file reads coincide with a lower file-loop rate and higher p50 than the serial baseline. The lower p99 is a counterexample to a uniform latency claim, so this is a limited performance observation, not a correctness failure; the todo remains the correct follow-up.

## Reproduction

Use the command in “Context and commands” with each suite name in the run-verdict table. The results document is committed after the measurements; its own commit is not the measurement commit.
