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

## What the baseline sets up

- M4 (passive close frees the slot) targets the client-closes-first row: 36/40 → expect all 40.
- M5 (eviction) and M6 (limits) target the `-c 8` RST abort and the matrix that replaces the limit probe.
- The stall row is the baseline's sharpest surprise and gets re-measured at every later milestone.
