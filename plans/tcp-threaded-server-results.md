# TCP threaded server — measured comparison

Parent document: `plans/tcp-threaded-server.md`. Every figure here is a QEMU claim. There are no pass or fail thresholds; the numbers record all four server configurations as measured.

## Context and commands

- Measurement commit for **all** trees: `7dc1ae001b839ec599b79e8984476106c8aa7aba`. The results document is committed separately after the measurements; its own commit is not the measurement commit.
- Host: Linux x86_64, 4 cores, Intel(R) Core(TM) i5-8500 CPU @ 3.00GHz.
- Acceleration: QEMU 10.2.1, explicit `ROSX_QEMU_ACCEL=tcg`, with `ROSX_QEMU_ICOUNT` unset. Every figure is TCG, not KVM or icount.
- Architecture: x86_64 only, as required by M4. Kernel: `target/rosx/release/rosx`; apps and ROM were built with `cargo xtask build x86_64` before the series.
- Command for every run: `env -u ROSX_QEMU_ICOUNT ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/glowing-comet/target/rosx/release/rosx ROSX_LOAD_REQUESTS=64 ROSX_LOAD_SERVER=<httpd|evhttpd|poolhttp> [ROSX_LOAD_WORKERS=<8|24>] bash .claude/skills/xtask-verify/scripts/suite.sh --wait 1800 <suite> cargo test -p tests-integration --test tcp_load -- --ignored --nocapture --test-threads=1`. `ROSX_LOAD_WORKERS` is unset for `httpd` and `evhttpd`.
- The driver is `tests-integration/tests/tcp_load.rs`; `ab` is ApacheBench. The matrix uses 64 requests; the limit, stall and mixed root cases use 40. All seven `tcp_load` cases ran in every suite. `ab`’s Connect column measures slirp and is not used. Rates are requests/second; p50/p99 are milliseconds; each cell is median `[minimum–maximum]` over the available summaries. An `n/3 summaries` cell has `3−n` missing `ab` summaries; `n/a` means no comparable three-run median.
- `Δ` is `(configuration median − httpd median) / httpd median × 100`; positive means a larger value. For elapsed time and memory delta, larger is not necessarily better. The 5% warning lines are comparison flags, not test failures or acceptance thresholds.

## Run verdicts

| Suite | Configuration | Head | Exit | Seconds | Tree |
|---|---|---|---:|---:|---|
| `m4-httpd-r1` | httpd | `7dc1ae001b83` | 0 | 736 | clean |
| `m4-httpd-r2` | httpd | `7dc1ae001b83` | 0 | 706.3 | clean |
| `m4-httpd-r3` | httpd | `7dc1ae001b83` | 0 | 712.5 | clean |
| `m4-evhttpd-r1` | evhttpd | `7dc1ae001b83` | 0 | 652.9 | clean |
| `m4-evhttpd-r2` | evhttpd | `7dc1ae001b83` | 0 | 634.1 | clean |
| `m4-evhttpd-r3` | evhttpd | `7dc1ae001b83` | 0 | 641.8 | clean |
| `m4-poolhttp-w8-r1` | poolhttp 8 | `7dc1ae001b83` | 0 | 654.3 | clean |
| `m4-poolhttp-w8-r2` | poolhttp 8 | `7dc1ae001b83` | 0 | 639.7 | clean |
| `m4-poolhttp-w8-r3` | poolhttp 8 | `7dc1ae001b83` | 0 | 698.3 | clean |
| `m4-poolhttp-w24-r1` | poolhttp 24 | `7dc1ae001b83` | 0 | 690.9 | clean |
| `m4-poolhttp-w24-r2` | poolhttp 24 | `7dc1ae001b83` | 0 | 635.6 | clean |
| `m4-poolhttp-w24-r3` | poolhttp 24 | `7dc1ae001b83` | 0 | 702 | clean |

Each suite passed all seven tests. The individual logs are `target/suite-logs/<suite>.log`.

## Limit probe — `ab -n 40 -c {1,8} -s 120`

| Case | httpd req/s | evhttpd req/s | Δ | poolhttp 8 req/s | Δ | poolhttp 24 req/s | Δ |
|---|---:|---:|---:|---:|---:|---:|---:|
| / `-c 1` | 13.64 [13.32–13.65] | 31.3 [30.07–31.78] | +129.5% | 32.22 [32.19–32.43] | +136.2% | 32.31 [32.01–35.56] | +136.9% |
| /file `-c 1` | 5.92 [5.79–5.97] | 7.45 [7.2–7.45] | +25.8% | 7.44 [7.19–7.46] | +25.7% | 7.29 [7.23–7.46] | +23.1% |
| / `-c 8` | 134.1 [99.54–156.77] | 176.45 [169.72–187.16] | +31.6% | 170.09 [165.3–181.33] | +26.8% | 173.6 [162.54–176.61] | +29.5% |
| /file `-c 8` | 7.43 [7.09–7.71] | 4.44 [4–4.79] | -40.2% | 4.26 [3.94–4.29] | -42.7% | 4.12 [3.69–4.48] | -44.5% |

Failed requests:

| Case | httpd | evhttpd | poolhttp 8 | poolhttp 24 |
|---|---:|---:|---:|---:|
| / `-c 1` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| /file `-c 1` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| / `-c 8` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| /file `-c 8` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |

## Matrix — `ROSX_LOAD_REQUESTS=64`, `ab -n 64 -c {1,4,8,16,32,64} -s 60`

| Case | httpd req/s | evhttpd req/s | Δ | poolhttp 8 req/s | Δ | poolhttp 24 req/s | Δ |
|---|---:|---:|---:|---:|---:|---:|---:|
| / `-c 1` | 13.82 [13.58–13.98] | 31.69 [25.32–33.8] | +129.3% | 33.51 [31.06–33.87] | +142.5% | 33.9 [32.95–34.09] | +145.3% |
| /file `-c 1` | 5.83 [5.66–5.87] | 7.49 [7.07–7.49] | +28.5% | 7.49 [7.08–7.5] | +28.5% | 7.42 [7.24–7.48] | +27.3% |
| / `-c 4` | 61.9 [58.54–74.74] | 101.9 [71.45–155.11] | +64.6% | 62.67 [55.55–166.71] | +1.2% | 67.82 [62.02–133.18] | +9.6% |
| /file `-c 4` | 7.52 [7.29–7.74] | 4.98 [4.73–7.31] | -33.8% | 7.11 [6.8–7.14] | -5.5% | 5.79 [5.68–7.39] | -23.0% |
| / `-c 8` | 154.6 [52.88–162.07] | 194.14 [191.36–197.18] | +25.6% | 180.87 [176.64–181.15] | +17.0% | 181.68 [178.5–183.43] | +17.5% |
| /file `-c 8` | 7.44 [7.27–7.7] | 4.68 [3.41–4.97] | -37.1% | 5.21 [5.05–5.4] | -30.0% | 5.47 [5.04–5.48] | -26.5% |
| / `-c 16` | 8.77 [8.41–10.94] | 10.81 [10.66–10.9] | +23.3% | 10.8 [10.19–59.5] | +23.1% | 10.66 [10.1–10.81] | +21.6% |
| /file `-c 16` | 6.43 [4.81–7.14] | 5.24 [4.62–6.07] | -18.5% | 5 [3.02–5.3] | -22.2% | 5.49 [5.24–5.68] | -14.6% |
| / `-c 32` | 3.26 [3.24–3.28] | 10.33 [9.78–10.33] | +216.9% | 9.85 [5.79–10.35] | +202.1% | 10.33 [10.33–10.72] | +216.9% |
| /file `-c 32` | 3.22 [1.99–3.22] | 4.88 [3.23–5.36] | +51.6% | 3.36 [3.3–3.43] | +4.3% | 6.25 [6.25–6.25] (1/3 summaries) | n/a |
| / `-c 64` | 2.01 [1.5–2.01] | 2.13 [2.13–2.15] | +6.0% | 2.12 [2.12–2.15] | +5.5% | 2.13 [2.12–2.13] | +6.0% |
| /file `-c 64` | 1.44 [1.17–1.47] | 1.82 [1.78–1.88] | +26.4% | 1.97 [1.96–2.05] | +36.8% | 1.91 [1.89–1.92] | +32.6% |

Failed requests:

| Case | httpd | evhttpd | poolhttp 8 | poolhttp 24 |
|---|---:|---:|---:|---:|
| / `-c 1` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| /file `-c 1` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| / `-c 4` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| /file `-c 4` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| / `-c 8` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| /file `-c 8` | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| / `-c 16` | 0 [0–1] | 0 [0–0] | 0 [0–3] | 0 [0–1] |
| /file `-c 16` | 0 [0–2] | 1 [0–3] | 1 [1–1] | 1 [0–6] |
| / `-c 32` | 4 [3–4] | 3 [2–5] | 3 [1–4] | 2 [0–3] |
| /file `-c 32` | 3 [2–7] | 7 [5–7] | 5 [5–18] | 3 [3–3] (1/3 summaries) |
| / `-c 64` | 13 [10–13] | 19 [14–19] | 21 [19–25] | 18 [17–20] |
| /file `-c 64` | 16 [13–17] | 26 [24–26] | 25 [21–30] | 25 [25–26] |

Matrix latency (p50 / p99 ms):

| `-c` | Path | httpd | evhttpd | poolhttp 8 | poolhttp 24 |
|---:|---|---:|---:|---:|---:|
| 1 | / | p50 72 [72–72] / p99 224 [199–225] | p50 31 [31–32] / p99 157 [154–160] | p50 31 [31–31] / p99 165 [163–166] | p50 31 [31–31] / p99 154 [134–165] |
| 1 | /file | p50 176 [174–176] / p99 193 [192–193] | p50 133 [131–135] / p99 152 [150–245] | p50 134 [133–139] / p99 153 [149–200] | p50 134 [133–135] / p99 155 [154–183] |
| 4 | / | p50 34 [22–35] / p99 116 [115–118] | p50 22 [21–28] / p99 120 [71–127] | p50 31 [21–34] / p99 106 [39–1100] | p50 27 [21–31] / p99 118 [106–121] |
| 4 | /file | p50 524 [511–540] / p99 1401 [551–1586] | p50 389 [386–411] / p99 6258 [6077–7720] | p50 395 [391–399] / p99 6100 [4570–7353] | p50 404 [395–410] / p99 6060 [5690–6164] |
| 8 | / | p50 33 [33–135] / p99 83 [81–1119] | p50 37 [37–38] / p99 52 [50–53] | p50 41 [41–42] / p99 53 [52–58] | p50 40 [35–40] / p99 50 [48–56] |
| 8 | /file | p50 1074 [1025–1082] / p99 1189 [1118–1938] | p50 502 [473–708] / p99 8520 [7331–17755] | p50 599 [534–608] / p99 6149 [6075–6152] | p50 495 [442–609] / p99 6210 [6088–6385] |
| 16 | / | p50 85 [51–1028] / p99 6051 [5764–6055] | p50 54 [46–55] / p99 5836 [5785–5954] | p50 38 [31–48] / p99 5827 [113–6185] | p50 53 [53–60] / p99 5905 [5816–6252] |
| 16 | /file | p50 2142 [2061–2191] / p99 3468 [3352–7434] | p50 1020 [979–1450] / p99 9403 [9265–11356] | p50 768 [642–1025] / p99 7254 [7036–18199] | p50 850 [696–999] / p99 8051 [6451–9324] |
| 32 | / | p50 5900 [5600–5901] / p99 18115 [18113–19037] | p50 52 [46–53] / p99 6175 [6174–6529] | p50 55 [50–59] / p99 6476 [6169–11024] | p50 45 [44–53] / p99 6176 [5941–6177] |
| 32 | /file | p50 6097 [5314–10048] / p99 19770 [19719–32103] | p50 2369 [1997–2372] / p99 13034 [11868–17988] | p50 2048 [2000–2094] / p99 18500 [17959–18606] | p50 1613 [1613–1613] (1/3 summaries) / p99 9813 [9813–9813] (1/3 summaries) |
| 64 | / | p50 25821 [11895–25870] / p99 31800 [31736–42583] | p50 6151 [6035–6380] / p99 29979 [29788–30015] | p50 6689 [6597–8263] / p99 30114 [29782–30162] | p50 6216 [6156–6381] / p99 30066 [30039–30194] |
| 64 | /file | p50 26773 [23890–29093] / p99 44177 [43442–54817] | p50 12298 [12296–12593] / p99 35012 [34033–35835] | p50 16508 [14085–16512] / p99 32469 [31205–32592] | p50 12294 [12288–12375] / p99 33374 [33207–33737] |

## Stall — silent connections followed by `ab -n 40 -c 1 -s 30`

| Case | httpd req/s | evhttpd req/s | Δ | poolhttp 8 req/s | Δ | poolhttp 24 req/s | Δ |
|---|---:|---:|---:|---:|---:|---:|---:|
| K=1 | 14.22 [14.01–14.22] | 33.81 [32.75–35.5] | +137.8% | 32.83 [32.55–35.05] | +130.9% | 35.31 [33.79–35.48] | +148.3% |
| K=4 | 8.1 [8.04–8.11] | 35.88 [34.76–36.02] | +343.0% | 36.01 [33.9–36.12] | +344.6% | 36.02 [36.01–36.24] | +344.7% |
| K=16 | 1.4 [1.4–1.57] | 33.59 [33.44–36.1] | +2299.3% | 16.27 [16.04–36.3] | +1062.1% | 34.8 [33.54–35.99] | +2385.7% |

Failed requests:

| Case | httpd | evhttpd | poolhttp 8 | poolhttp 24 |
|---|---:|---:|---:|---:|
| K=1 | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| K=4 | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |
| K=16 | 0 [0–0] | 0 [0–0] | 0 [0–0] | 0 [0–0] |

Stall elapsed seconds and failed requests:

| Held silent connections | httpd | evhttpd | poolhttp 8 | poolhttp 24 |
|---:|---:|---:|---:|---:|
| 1 | 2.8 [2.8–2.9]s / 0 [0–0] | 1.2 [1.1–1.2]s / 0 [0–0] | 1.2 [1.1–1.2]s / 0 [0–0] | 1.1 [1.1–1.2]s / 0 [0–0] |
| 4 | 4.9 [4.9–5]s / 0 [0–0] | 1.1 [1.1–1.2]s / 0 [0–0] | 1.1 [1.1–1.2]s / 0 [0–0] | 1.1 [1.1–1.1]s / 0 [0–0] |
| 16 | 28.5 [25.5–28.6]s / 0 [0–0] | 1.2 [1.1–1.2]s / 0 [0–0] | 2.5 [1.1–2.5]s / 0 [0–0] | 1.2 [1.1–1.2]s / 0 [0–0] |

## Mixed `/` and `/file` load — `ab -n 40 -c 1` plus a file-loop client

| Measurement | httpd | evhttpd | Δ | poolhttp 8 | Δ | poolhttp 24 | Δ |
|---|---:|---:|---:|---:|---:|---:|---:|
| root `ab` req/s | 6.88 [6.69–6.97] | 19.73 [19.65–19.86] | +186.8% | 18.8 [18.06–19.47] | +173.3% | 18.5 [18.22–19.68] | +168.9% |
| file-loop req/s | 6.84 [6.71–6.98] | 6.21 [6.2–6.24] | -9.2% | 5.97 [5.69–6.09] | -12.7% | 5.84 [5.63–5.86] | -14.6% |
| file-loop p50 ms | 134.6 [134–135] | 152.5 [151.5–153.4] | +13.3% | 154.4 [151.3–154.6] | +14.7% | 157.6 [156.8–161.9] | +17.1% |
| file-loop p99 ms | 242.2 [235.7–251.3] | 276.9 [263.3–277.8] | +14.3% | 280.1 [248.6–284.9] | +15.6% | 259.8 [255.2–295.2] | +7.3% |
| file-loop completed | 41 [41–41] | 13 [13–13] | — | 13 [13–13] | — | 13 [12–13] | — |
| file-loop failed | 0 [0–0] | 0 [0–0] | — | 0 [0–0] | — | 0 [0–0] | — |

## Other cases

| Measurement | httpd | evhttpd | Δ | poolhttp 8 | Δ | poolhttp 24 | Δ |
|---|---:|---:|---:|---:|---:|---:|---:|
| 40 half-close requests, elapsed s | 2.13 [2.08–2.15] | 0.53 [0.52–0.53] | -75.3% | 0.53 [0.43–0.53] | -75.3% | 0.52 [0.52–0.53] | -75.3% |
| Idle free memory, KiB | 127003 [127003–127003] | 126986 [126986–126986] | — | 126483 [126483–126483] | — | 125447 [125447–125447] | — |
| Free memory with 4 held connections, KiB | 126930 [126930–126930] | 126938 [126938–126938] | — | 126435 [126435–126435] | — | 125399 [125399–125399] | — |
| Free-memory delta with 4 held connections, KiB | 73 [73–73] | 48 [48–48] | -34.2% | 48 [48–48] | -34.2% | 48 [48–48] | -34.2% |
| `/file` body versus host `cat` ELF, bytes | 69376 [69376–69376] | 69376 [69376–69376] | — | 69376 [69376–69376] | — | 69376 [69376–69376] | — |
| `/file` body identical | 3/3 | 3/3 | — | 3/3 | — | 3/3 | — |

All configurations answered all 40 half-close requests with status 200, with zero timeouts and zero failures in every run. The file body was byte-identical to the host `cat` ELF in every run.

## Console diagnostics

| Configuration | Scanned cells | `segment ... not sent` lines | `Congested` lines | Missing diagnostic scans |
|---|---:|---:|---:|---:|
| httpd | 60 | 0 | 0 | 0 |
| evhttpd | 60 | 0 | 0 | 0 |
| poolhttp 8 | 60 | 0 | 0 | 0 |
| poolhttp 24 | 60 | 0 | 0 | 0 |

Every `ab` cell was scanned after its request: 60 cells per configuration across three runs, 240 cells total. Every scan reported zero of both diagnostics.

## Missing summaries

- `m4-poolhttp-w24-r1`, matrix `-c 32 /file`: `ab` timed out after 70.3 s with no summary.
- `m4-poolhttp-w24-r3`, matrix `-c 32 /file`: `ab` timed out after 72.7 s with no summary.
- The other 238 `ab` cells have summaries. The affected matrix cell is shown as `1/3 summaries`; no value is invented for the missing runs.

## Comparison warnings

WARNING: threshold exceeded: Limit probe / `-c 1` evhttpd, x86_64, +129.5% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 1` poolhttp-w8, x86_64, +136.2% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 1` poolhttp-w24, x86_64, +136.9% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 1` evhttpd, x86_64, +25.8% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 1` poolhttp-w8, x86_64, +25.7% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 1` poolhttp-w24, x86_64, +23.1% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 8` evhttpd, x86_64, +31.6% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 8` poolhttp-w8, x86_64, +26.8% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 8` poolhttp-w24, x86_64, +29.5% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 8` evhttpd, x86_64, -40.2% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 8` poolhttp-w8, x86_64, -42.7% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 8` poolhttp-w24, x86_64, -44.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 1` evhttpd, x86_64, +129.3% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 1` poolhttp-w8, x86_64, +142.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 1` poolhttp-w24, x86_64, +145.3% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 1` evhttpd, x86_64, +28.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 1` poolhttp-w8, x86_64, +28.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 1` poolhttp-w24, x86_64, +27.3% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 4` evhttpd, x86_64, +64.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 4` poolhttp-w24, x86_64, +9.6% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 4` evhttpd, x86_64, -33.8% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 4` poolhttp-w8, x86_64, -5.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 4` poolhttp-w24, x86_64, -23.0% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 8` evhttpd, x86_64, +25.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 8` poolhttp-w8, x86_64, +17.0% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 8` poolhttp-w24, x86_64, +17.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 8` evhttpd, x86_64, -37.1% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 8` poolhttp-w8, x86_64, -30.0% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 8` poolhttp-w24, x86_64, -26.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 16` evhttpd, x86_64, +23.3% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 16` poolhttp-w8, x86_64, +23.1% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 16` poolhttp-w24, x86_64, +21.6% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 16` evhttpd, x86_64, -18.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 16` poolhttp-w8, x86_64, -22.2% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 16` poolhttp-w24, x86_64, -14.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 32` evhttpd, x86_64, +216.9% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 32` poolhttp-w8, x86_64, +202.1% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 32` poolhttp-w24, x86_64, +216.9% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 32` evhttpd, x86_64, +51.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 64` evhttpd, x86_64, +6.0% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 64` poolhttp-w8, x86_64, +5.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 64` poolhttp-w24, x86_64, +6.0% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 64` evhttpd, x86_64, +26.4% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 64` poolhttp-w8, x86_64, +36.8% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 64` poolhttp-w24, x86_64, +32.6% (limit 5%)
WARNING: threshold exceeded: Stall K=1 evhttpd, x86_64, +137.8% (limit 5%)
WARNING: threshold exceeded: Stall K=1 poolhttp-w8, x86_64, +130.9% (limit 5%)
WARNING: threshold exceeded: Stall K=1 poolhttp-w24, x86_64, +148.3% (limit 5%)
WARNING: threshold exceeded: Stall K=4 evhttpd, x86_64, +343.0% (limit 5%)
WARNING: threshold exceeded: Stall K=4 poolhttp-w8, x86_64, +344.6% (limit 5%)
WARNING: threshold exceeded: Stall K=4 poolhttp-w24, x86_64, +344.7% (limit 5%)
WARNING: threshold exceeded: Stall K=16 evhttpd, x86_64, +2299.3% (limit 5%)
WARNING: threshold exceeded: Stall K=16 poolhttp-w8, x86_64, +1062.1% (limit 5%)
WARNING: threshold exceeded: Stall K=16 poolhttp-w24, x86_64, +2385.7% (limit 5%)
WARNING: threshold exceeded: mixed root `ab` req/s evhttpd, x86_64, +186.8% (limit 5%)
WARNING: threshold exceeded: mixed root `ab` req/s poolhttp-w8, x86_64, +173.3% (limit 5%)
WARNING: threshold exceeded: mixed root `ab` req/s poolhttp-w24, x86_64, +168.9% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s evhttpd, x86_64, -9.2% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s poolhttp-w8, x86_64, -12.7% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s poolhttp-w24, x86_64, -14.6% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms evhttpd, x86_64, +13.3% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms poolhttp-w8, x86_64, +14.7% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms poolhttp-w24, x86_64, +17.1% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms evhttpd, x86_64, +14.3% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms poolhttp-w8, x86_64, +15.6% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms poolhttp-w24, x86_64, +7.3% (limit 5%)
WARNING: threshold exceeded: other 40 half-close requests, elapsed s evhttpd, x86_64, -75.3% (limit 5%)
WARNING: threshold exceeded: other 40 half-close requests, elapsed s poolhttp-w8, x86_64, -75.3% (limit 5%)
WARNING: threshold exceeded: other 40 half-close requests, elapsed s poolhttp-w24, x86_64, -75.3% (limit 5%)
WARNING: threshold exceeded: other Free-memory delta with 4 held connections, KiB evhttpd, x86_64, -34.2% (limit 5%)
WARNING: threshold exceeded: other Free-memory delta with 4 held connections, KiB poolhttp-w8, x86_64, -34.2% (limit 5%)
WARNING: threshold exceeded: other Free-memory delta with 4 held connections, KiB poolhttp-w24, x86_64, -34.2% (limit 5%)

## Reading

- The tables record throughput, failures, latency and memory without assigning a cause to high-concurrency failures. The pooled configurations use 8 and 24 workers respectively; `httpd` and `evhttpd` retain their existing single-channel designs.
- The two missing `poolhttp` 24-worker summaries are measurement results, not hidden passes or reasons to discard the runs.
- The mixed case shows the blocking-VFS trade-off directly in the measured file-loop rate and latency; no non-blocking VFS claim is made by this document.

## Reproduction

Use the command in “Context and commands” with each suite name in the run-verdict table. Set `ROSX_LOAD_SERVER=poolhttp` and `ROSX_LOAD_WORKERS=8` or `24` for the pooled rows. The results document is committed after the measurements; its own commit is not the measurement commit.
