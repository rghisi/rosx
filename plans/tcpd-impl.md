# tcpd — implementation evidence log

Parent document: `plans/tcpd.md`. Base: `main@d68d2c3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

## Milestones

### M0 — pin the behaviour

Edits:

- `apps/ipd/src/stack.rs`: one new host test, `protocol_6_datagrams_travel_both_ways_at_the_mtu_edge` — a 1480-byte protocol-6 payload (`MAX_IP_DATAGRAM_BYTES - HEADER_BYTES`) sends through `MockDevice` and decodes back with the payload intact, and a 1480-byte protocol-6 datagram arriving on the wire is delivered as `Event::Datagram` (settles Unverified 4: `ipd` carries a full-MTU TCP segment both ways without refusal; the daemon-side cap `MAX_IP_PAYLOAD_BYTES = 1480` equals the stack-side ceiling, so nothing between the two drops it).

Findings:

- **Routing pin (M0 item 2):** today's subscriber routing sits in `Daemon::push_datagram` inside `apps/ipd/src/main.rs`, and the `ipd` bin is `test = false`, so the routing is not host-exercisable as written; the `ipd` lib crate exposes only `arp_cache`, `device` and `stack`. The filter (`subscriber.icmp_kind != KIND_ALL && (protocol != 1 || subscriber.icmp_kind != icmp_kind)`) is therefore pinned for the first time at M4's `subscribers` library type, exactly as the plan anticipated. No production change in M0.

- **Heap measurement (M0 item 3, settles Unverified 3).** Throwaway probe app `hprobe` (not committed; built per arch, staged on the session boot master through a temporary `APP_DIRECTORIES` row, then every trace reverted): it (a) scans single `Syscall::alloc` sizes down from 64 MiB, (b) holds eight 16 KiB allocations at once (the tcpd buffer pattern), (c) drains 4 KiB chunks until `alloc` returns 0. Ran under the harness on both arches (`ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<release kernel> cargo test -p tests-integration --test heap_probe`):

  | arch | largest single allocation | 8 × 16 KiB held | total 4 KiB chunks |
  |---|---|---|---|
  | x86_64 | 67108864 B (64 MiB, first size tried — succeeded) | 8 of 8 | 129507328 B (123.5 MiB) |
  | x86_32 | 67108864 B (64 MiB, first size tried — succeeded) | 8 of 8 | 130281472 B (124.25 MiB) |

  A user daemon can hold the plan's worst case (8 connections × 16 KiB = 128 KiB) roughly a thousand times over on both arches. The connection cap stays at 8; M3 does not lower it. (The x86_32 run printed all three lines and then missed the 180 s prompt window — a throwaway-harness artefact of the probe leaking ~124 MiB before exit, not a measurement failure; the numbers above are its printed output.)

- **usrlib count (M0 item 4):** `cargo test -p usrlib` on this tree: 47 passed (lib target) + 3 passed (second target) + 0 doc-tests — matches the plan's 47 baseline.

Commands and results:

- `cargo test -p ipd` → 41 passed, 0 failed (40 existing + `protocol_6_datagrams_travel_both_ways_at_the_mtu_edge`). Proves the M0.1 pin on unchanged production code.
- `cargo test -p usrlib` → 47 + 3 passed. Proves the baseline the plan records.
- Gate `cargo xtask check` (suite `check`, `--no-quiet`): **PASS, exit=0, head 2a4634d, 49 s**, `DIRTY-TREE` — the dirty tree held exactly the M0 change (the stack test and this log), so the verdict covers the commit content. Log: `target/suite-logs/check.log`.

### M1 — `usrlib::random`

M0 commit: `400b044`.

Edits:

- `usrlib/src/random.rs`: `Pcg32` — caller-owned PCG32 (XSH-RR over the 64-bit LCG, multiplier 6364136223846793005), `new(seed, stream)` following `pcg32_srandom_r` (state 0, `inc = (stream << 1) | 1`, step, add seed, step), `next_u32` and `next_below(bound)` (Lemire rejection; bound 0 answers 0). `pub mod random;` in `usrlib/src/lib.rs`. No global state, no new `unsafe`, u64 integer arithmetic only.

Gate:

- `cargo test -p usrlib` → 52 passed (47 baseline + 5 new), 0 failed. The reference test pins the six published values for `Pcg32::new(42, 54)` (`a15c02b7 7b47f409 ba1d3330 83d2f293 bfa4784b cbed606e`, the same stream upstream `pcg-c` prints), plus the bound-0/1 edges, 10 000 in-range draws covering every value of `next_below(7)`, seed sensitivity and reproducibility. Proves the generator is the standard PCG32 before the core consumes it. `cargo xtask check` is judged at the M1–M3 head, per the plan.

### M2 — `net-protocol::tcp`

M1 commit: `5402533`.

Edits:

- `protocol/net/src/tcp.rs`: the total segment codec — `Flags` (FIN/SYN/RST/PSH/ACK; the URG bit decodes but is masked out), `Segment`/`SegmentSpec`, `decode` (pseudo-header checksum, data offset 5..15, MSS parsed, end-of-list/no-op/unknown length-prefixed options skipped, malformed option an error), `encode` (MSS option only on a SYN, ceiling 1480 bytes over header+payload), `seq_lt`/`seq_le`/`seq_diff` (RFC 1982 wrapping arithmetic), `TcpError`.
- `protocol/net/src/ipv4.rs`: `PROTO_TCP = 6`. `pub mod tcp;` in `protocol/net/src/lib.rs`.

Gate:

- `cargo test -p net-protocol` → 71 passed, 0 failed (60 baseline + 11 new). The new tests pin: the SYN-with-MSS round trip; an odd-payload data segment checksumming and decoding; a flipped payload byte and flipped pseudo-header address bytes each failing with `BadChecksum`; data offsets 0/1/4 refused with `BadOffset`; truncation at every length of a 24-byte SYN erroring without panic; unknown and malformed options (skipped / `BadOption`); the sequence functions agreeing across the 2^32 wrap (including 1000 wrap-point pairs); the 1480-byte ceiling encoding at 1480 and refusing 1481, with and without the MSS option; and a pinned plain-ACK wire image. `cargo xtask check` is judged at the M1–M3 head, per the plan.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | throwaway probe app named heapprobe (9 chars) staged onto the FAT volume hid behind an LFN entry the FAT engine skips, so the shell answered Unknown command; renamed to hprobe (fits 8.3); the harness copy path has no 8.3 name check (xtask's require_names_fit_8_3 covers only USER_APPS) | ENV-TRAP | two failed QEMU runs (~6 min)
M0 | first cold-build script used arch/x86_64/rosx-user.json (the tests-integration facts strings read relative to arch/); cargo rejected the path; correct paths are arch/x86/x86_64/rosx-user.json and arch/x86/x86_32/rosx-i486-user.json | ENV-TRAP | one failed launch
M1 | first M1 commit failed check-style: random.rs was written without a final newline; appended and recommitted | TASK | one failed gated commit
M2 | first net-protocol test run failed 4 of 11 new tests: seq_lt formula inverted vs RFC 1982, hand-built header missing the urgent-pointer bytes, option length/value byte mismatches and a missing 4-byte pad in the test fixtures — all caught by the tests themselves on the first run | TASK | one failed test run (~1 min)
