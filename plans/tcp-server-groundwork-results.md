# TCP server groundwork — measured results

Parent document: `plans/tcp-server-groundwork.md`. Every figure here is a QEMU claim. Run with:

```
ROSX_KERNEL_ELF=<absolute kernel path> cargo test -p tests-integration --test tcp_load -- --ignored --nocapture --test-threads=1
```

The driver is `tests-integration/tests/tcp_load.rs`; `ab` is ApacheBench (`apache2-utils`). `ab`'s "Connect" column measures slirp, not the guest, and is ignored. There are no pass or fail thresholds; the numbers record the server as it is.

## Baseline — unchanged `tcpd` (M3)

- Commit: `065e4367` (head every run below; `tcpd` unchanged from `main@c8d18a0`).
- Command: `env ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<abs kernel> cargo test -p tests-integration --test tcp_load -- --ignored --nocapture --test-threads=1`, kernels `target/rosx/release/rosx` (x86_64) and `target/rosx-i486/release/rosx-x86_32` (x86_32).
- Host: Linux x86_64, 4 cores, Intel(R) Core(TM) i5-8500 CPU @ 3.00GHz.
- Acceleration: QEMU 10.2.1, no `-accel` flag and no `/dev/kvm` access for the harness user — every figure is TCG.
- Runs: x86_64 r2/r3/r4 (three complete runs; r1 lost its `ab` cases to a test-code bug and is noted only where its non-`ab` cases agree), x86_32 r1/r2/r3. Suite logs `load_m3_*` in `target/suite-logs/`.

### Limit probe (`ab -n 40 -c {1,8} -s 120`)

| Case | x86_64 elapsed (r2/r3/r4) | x86_64 result | x86_32 elapsed (r1/r2/r3) | x86_32 result |
|---|---|---|---|---|
| `/` `-c 1` | 171.6 / 171.4 / 170.8 s | 40/40 complete, 0 failed, 0.23 req/s, ~4.27 s mean | 156.7 / 156.7 / 156.7 s | 40/40 complete, 0 failed, 0.26 req/s |
| `/file` `-c 1` | 168.4 / 168.3 / 168.3 s | 40/40 complete, 0 failed, 0.24 req/s | 169.3 / 168.9 / 169.3 s | 40/40 complete, 0 failed, 0.24 req/s |
| `/` `-c 8` | 105.3 / 105.3 / 105.3 s | `ab` aborted: `apr_socket_recv: Connection reset by peer (104)`, no summary | 105.9 / 104.8 / 104.9 s | same abort pattern (elapsed only; pre-diagnostics runs) |
| `/file` `-c 8` | 106.2 / 106.1 / 106.1 s | same RST abort | 105.0 / 105.0 / 105.0 s | same pattern |

Reading: at `-c 1` every request completes — the ~4.2 s per-request pace keeps the new-connection rate at or just under the 30 s slot turnover, so the 8-slot cap never bites and throughput, not failure, is the ceiling. At `-c 8` the guest (or slirp) resets connections mid-benchmark and `ab` exits without its summary; the elapsed figure is where `ab` died. The plan's "at most 8 new connections per 30 s" arithmetic is confirmed as the pacing constraint, not a wall at this rate.

### Client closes first (40 sequential half-close requests)

| Arch | answered 200 | timed out | elapsed (median of runs) |
|---|---|---|---|
| x86_64 | 36/40 (r1/r2/r3/r4 identical) | 4 | 145.9 / 145.4 / 140.8 s (r2/r3/r4); r1: 145.6 s |
| x86_32 | 38/40 (r1/r2/r3 identical) | 2 | 122.3 / 122.2 / 122.5 s |

Reading: the passive closer keeps its slot 30 s (the M0 pin), so the sequential half-close rate outruns slot turnover and the last requests time out at the 30 s read timeout. This is the number M4 moves.

### Content (`/file` against the host `cat` ELF)

| Arch | guest bytes | host bytes | identical |
|---|---|---|---|
| x86_64 | 70048 | 70048 | yes — every run |
| x86_32 | 64004 | 64004 | yes — every run |

The plan's `Unverified` — that the disk copy is byte-identical — is resolved: it is.

### Stall (K silent connections, then `ab -n 40 -c 1 -s 30`)

| Held | x86_64 elapsed (r2/r3/r4) | x86_32 elapsed (r1/r2/r3) | result |
|---|---|---|---|
| K = 1 | 30.5 / 30.5 / 30.5 s | 30.3 / 30.3 / 30.3 s | `ab` aborted: `apr_pollset_poll: The timeout specified has expired (70007)` — no request answered within 30 s |
| K = 4 | 32.4 / 32.4 / 32.4 s | 32.1 / 98.2 / 33.1 s | same abort; the x86_32 r2 outlier is the same abort, slower |
| K = 16 | 30.0 / 30.0 / 47.7 s | 30.0 / 30.0 / 30.0 s | same abort |

Reading: at baseline even one silent connection stops the service for the whole `ab` window — `ab` gets no answer within its 30 s and exits without a summary. The mechanism was not investigated at M3; the baseline records the behaviour, and M4–M6 re-measure after each change.

### Memory (`mem` idle vs 4 held silent connections)

| Arch | idle free | held free | delta | per connection |
|---|---|---|---|---|
| x86_64 | 127061 KiB | 126980 KiB | 81 KiB | ~20.3 KiB |
| x86_32 | 127446 KiB | 127366 KiB | 80 KiB | ~20 KiB |

Identical in every run of both arches. Each held connection costs one 8 KiB receive buffer plus overhead; the two 8 KiB buffers per slot are heap-allocated on demand.

## After M4 — passive close frees its slot

- Commit: `b0e7f0fd` + the M4 change to `apps/tcpd/src/core.rs` (head of the M4 commit; `tcpd` only).
- Same host, same TCG, same command shape as the baseline; suites `closes_m4_x86_64` and `closes_m4_x86_32` (one run each — the case is deterministic; every baseline run agreed to the request).

| Case | baseline x86_64 | after M4 x86_64 | baseline x86_32 | after M4 x86_32 |
|---|---|---|---|---|
| Client closes first | 36/40 answered, 4 timed out, ~145 s | **40/40 answered, 0 timed out, 2.07 s** | 38/40 answered, 2 timed out, ~122 s | **40/40 answered, 0 timed out, 2.07 s** |

The gain is exactly where the plan predicted: the passive closer no longer holds its slot for 30 s, so the sequential half-close client never outruns slot turnover. As the plan says, `ab` lets the server close first, so the limit-probe rows do not move at this milestone; M5 (eviction) and M6 (limits) own those.

## After M5 — eviction and four-tuple reuse

- Head: `d075918d` + the M5 change (`apps/tcpd/src/core.rs`, `docs/architecture/network-and-ip.md`). Suites `tcp_m5_*`, `probe_m5_*`, `matrix_m5_x86_64*` in `target/suite-logs/`.
- Scope decision by the maintainer: the matrix runs on x86_64 only, at a reduced request count. The plan's `-n 1000` did not run; `ab` refuses a concurrency above the request count, so the first `-n 10` matrix left `-c 16/32/64` invalid and the recorded matrix uses `ROSX_LOAD_REQUESTS=64` — the full curve at the smallest count that makes every cell legal. The test keeps the plan's 1000 as its default; the override is the env var.

### Limit probe (`ab -n 40 -c {1,8} -s 120`), one run per arch

| Case | baseline x86_64 | after M5 x86_64 | after M5 x86_32 |
|---|---|---|---|
| `/` `-c 1` | 0.23 req/s, 40/40 | **13.66 req/s, 40/40** (2.9 s) | **21.02 req/s, 40/40** (1.9 s) |
| `/file` `-c 1` | 0.24 req/s, 40/40 | **6.05 req/s, 40/40** (6.6 s) | **5.06 req/s, 40/40** (7.9 s) |
| `/` `-c 8` | RST abort, no summary | **6.65 req/s, 39/40, 1 failed** (6.0 s) | **6.62 req/s, 39/40, 1 failed** (6.0 s) |
| `/file` `-c 8` | RST abort, no summary | **6.40 req/s, 40/40** (6.3 s) | **6.16 req/s, 40/40** (6.5 s) |

The eviction turns the baseline's ~4.2 s per-request stall into a 6–21 req/s service, and the `-c 8` RST abort becomes a completed benchmark with at most one failed request. The x86_32 `-c 1` figure beating x86_64 is a QEMU TCG artifact, not a kernel difference; both are claims about the emulator.

### First matrix (`ab -n 64 -c {1,4,8,16,32,64} -s 60`, x86_64 only, one run)

| `-c` | `/` req/s (failed) | `/file` req/s (failed) |
|---|---|---|
| 1 | 13.87 (0) | 6.05 (0) |
| 4 | **52.99 (0)** | **7.62 (0)** |
| 8 | 10.56 (0) | 3.49 (0) |
| 16 | 2.14 (1) | 1.51 (0) |
| 32 | RST abort at 75.3 s | RST abort at 75.4 s |
| 64 | RST abort at 75.5 s | RST abort at 80.4 s |

The curve peaks at `-c 4` — `httpd` serves one connection at a time, so concurrency beyond a few only adds contention — then falls apart at `-c 16` and above, where the guest or slirp resets connections and `ab` exits without a summary. Those resets are the phenomenon the plan flags for M6 ("32 connections may overflow `ipd`'s 32-message mailbox"); M6 re-measures the matrix when it raises the limits — at the maintainer's M5 scope (`-n 64`, x86_64 only), not the plan's `-n 1000`.

## After M6 — the raised limits

- Head: `b0f1f7c1` + the M6 change (`MAX_CONNECTIONS = 32`, `MAX_BACKLOG = 16`, derived `ConnId` layout, heap slot table). Suites `tcp_m6_*`, `probe_m6_*`, `stall_m6_x86_64`, `memory_m6_x86_64`, `matrix_m6_x86_64_n64` in `target/suite-logs/`. Scope stays the maintainer's M5 decision: matrix on x86_64 only at `-n 64`; the probe runs on both arches as the standing rule says; stall and memory on x86_64.

### Limit probe (`ab -n 40 -c {1,8} -s 120`), one run per arch

| Case | baseline | after M5 | after M6 x86_64 | after M6 x86_32 |
|---|---|---|---|---|
| `/` `-c 1` | 0.23 req/s | 13.66 req/s | 13.79 req/s, 40/40 (2.9 s) | 24.74 req/s, 40/40 (1.6 s) |
| `/file` `-c 1` | 0.24 req/s | 6.05 req/s | 5.99 req/s, 40/40 (6.7 s) | 5.24 req/s, 40/40 (7.6 s) |
| `/` `-c 8` | RST abort | 6.65 req/s, 1 failed | **154.64 req/s, 40/40, 0 failed** (0.3 s) | **130.06 req/s, 40/40, 0 failed** (0.3 s) |
| `/file` `-c 8` | RST abort | 6.40 req/s, 0 failed | 7.59 req/s, 40/40 (5.3 s) | 6.07 req/s, 40/40 (6.6 s) |

With 32 slots the eight concurrent probe connections no longer contend for a table that holds eight, and the `/` `-c 8` cell — the baseline's RST abort — completes 40/40 at 130–155 req/s on both arches.

### Stall (`ab -n 40 -c 1 -s 30` under K silent connections, x86_64)

| Held | baseline | after M6 |
|---|---|---|
| K = 1 | 30.5 s, timeout, no summary | 40/40, **14.26 req/s** (2.8 s) |
| K = 4 | 32.4 s, timeout, no summary | 40/40, **8.10 req/s** (4.9 s) |
| K = 16 | 47.7 s, timeout, no summary | 40/40, **1.40 req/s** (28.6 s) |

Every baseline stall round hit `ab`'s 30 s timeout with no summary; after M6 every round completes with zero failures. K = 16 slows the service to 1.40 req/s — `httpd` serves one connection at a time and the 16 silent connections hold slots and the accept turn — but the service survives, which is what the case pins.

### Matrix (`ab -n 64 -c {1,4,8,16,32,64} -s 60`, x86_64, three runs, medians with the spread)

Suites `matrix_r2_x86_64_a/b/c` (232–234 s each). The guest console is scanned after every cell: **0 `segment ... not sent` lines in all 36 cells** (`LOAD guest console: 0 ...` per cell in the logs). The earlier single-run table (`matrix_m6_x86_64_n64`) predates the console scan and the percentile filter fix, so it is superseded here.

| `-c` | `/` req/s (failed) | `/file` req/s (failed) | `/` p50/p99 ms | `/file` p50/p99 ms |
|---|---|---|---|---|
| 1 | 13.90, 13.81–14.06 (0) | 6.11, 6.04–6.17 (0) | 72 / 194 | 165 / 187 |
| 4 | 82.55, 68.00–87.60 (0) | 7.91, 7.86–8.07 (0) | 22 / 115 | 496 / 517 |
| 8 | **174.22**, 139.56–176.22 (0) | 7.86, 7.78–7.91 (0) | 35 / 83 | 1004 / 1042 |
| 16 | 8.60, 8.46–8.66 (0) | 6.62, 6.14–6.79 (0–1) | 43 / 6027 | 2043 / 3369 |
| 32 | 3.26, 3.24–3.28 (3) | 3.22, 3.21–3.22 (3) | 5915 / 18129 | 6048 / 19741 |
| 64 | 2.01, 2.00–2.01 (13) | 1.39, 1.34–1.39 (17) | 27950 / 31808 | 29089 / 46098 |

The M5 matrix's `-c 32`/`-c 64` RST aborts (no summary at all) become completed runs with partial failures at M6. What is measured: the runs complete, the failure counts are the table's, and the guest console logged 0 `segment ... not sent` lines — `tcpd`'s `send_ip` path reported no failure in any cell. The **causes of the failures are Unverified**: the scan cannot rule out `tcpd` dropping SYNs silently once the 16-deep backlog is full (the `-c 32` and `-c 64` cells exceed that number), and it says nothing about the httpd serial service or guest-side losses. The earlier attribution to `push_holding` was wrong: that FIFO carries data to `tcpd` clients, while segments go to `ipd` through `Channel::send_holding`. The `-c 8` `/` cell peaks at 139–176 req/s; the `-c 4` spread (68–88) is the widest of the clean cells.

The limit probe was re-run with the console scan too (`probe_r1_x86_64`, PASS, 79 s): 40/40 in every cell, 0 `not sent` lines, `/` `-c 8` at 97.17 req/s — same shape as `probe_m6_x86_64`'s 154.64, the run-to-run spread of a TCG host.

**Recorded deviations** (the plan's recording rule asks for at least 3 runs with median and spread): the M4 client-closes-first pair, the M5 and M6 probes, the M6 stall and memory cases, and the first M5/M6 matrices each ran **once** on their head; only the M3 baseline and this review round's matrix meet the 3-run rule. The single-run figures above are point measurements, not medians. The p50/p99 columns exist only for this matrix — `run_ab`'s percentile filter matched one leading space where `ab` prints two, so no earlier run logged them (friction log, R1).

### Memory

`mem` idle 127062 KiB free, 4 held connections 126990 KiB free — **72 KiB delta, ~18 KiB per held connection**, matching the baseline's ~20 KiB per connection: the two 8 KiB buffers still ride the heap per slot, and the heap slot table itself costs nothing measurable at this scale. Worst case for 32 live connections stays the plan's 512 KiB of buffers, only while connections live.

## What the baseline sets up

- M4 (passive close frees the slot) targets the client-closes-first row: 36/40 → expect all 40.
- M5 (eviction) and M6 (limits) target the `-c 8` RST abort and the matrix that replaces the limit probe.
- The stall row is the baseline's sharpest surprise and gets re-measured at every later milestone.
