# TCP server groundwork — implementation evidence log

Parent document: `plans/tcp-server-groundwork.md`. Base: `main@c8d18a0`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M2 (design review): `httpd` sits in the app layer and names only protocol client types (`TcpListener`/`TcpStream`, `Vfs`) — the same layering `tcp` and `cat` use; no new trait. The kernel never sees HTTP: the whole grammar is userland in `http-protocol`, so "the kernel never interprets payloads" holds by construction. The `system` change is the `APP_DIRECTORIES` registration the plan mandates — a boot-disk table, not a wire format — and `protocol/http` is the crate the approved plan names; both arch-rules arrows (`http-protocol:`, `httpd:`) are the plan's, no third-party dependency enters. Wrong-route surface: paths are fixed (`/`, `/file`, everything else 404) and the `/file` argument is validated by vfsd, not by httpd. The one-connection loop holds one `Vfs` connection for the daemon's life and opens one TCP connection per request. x86_32 cost: `httpd` is in the 53-app roster and the ISA audit passes 486-clean; the integration suite passed on x86_32 unchanged. New crate directories got `subsystem-map.tsv` lines (`protocol/http/*`, `apps/httpd/*` → `network-and-ip.md`) in the same commit.
- M3 (design review): no stop triggers — the milestone touches only `tests-integration/` and `plans/`. The load test names only the public `QemuSession`/`shared` API, changes no wire format and no crate dependency (`ab` is a host tool, not a Rust dependency, as `docs/decisions/tcp-load-test-uses-apachebench.md` records); every case is `#[ignore]` so no gate runs it. The results file is the plan's own evidence artifact; no architecture doc claims a load number yet. x86_32 cost: the suite ran to completion three times on x86_32 under TCG.
- M4 (design review): no stop triggers — the change is inside `apps/tcpd/src/core.rs` plus the two plan files; no wire format, no `system`/`protocol/*` change, no new dependency. The state machine keeps every invariant: `Closing` serves only the simultaneous-close path, `LastAck` is the passive-close path whose slot frees on the ACK of its FIN with a generation bump so a stale `ConnId` fails closed (pinned by the flipped test), `TimeWait` keeps its 30 s, and `network-and-ip.md` claims no passive-close retention, so no doc line goes false (the plan assigns the doc update to M5). Measurements: both arches re-measured in the same commit series — 40/40 client-closes-first on x86_64 and x86_32, recorded in the results file next to the baseline rows.
- M5 (design review): no stop triggers — `apps/tcpd/src/core.rs`, one `docs/architecture/` line, the load test and the plan files; no wire format, no `system`/`protocol/*` change, no new dependency. The eviction rule is the decision file's (`docs/decisions/tcpd-evicts-time-wait-when-full.md`): only `TimeWait` is evicted, earliest `time_wait_end` first, and the generation bump keeps a stale `ConnId` failing closed, so no user-visible contract changes. The four-tuple reuse follows RFC 1122 4.2.2.13 and narrows `network-and-ip.md`'s old "a SYN on a TimeWait four-tuple draws nothing" claim — the doc line is updated in the same commit. The matrix scope (`-n 64`, x86_64 only, env override in the test) is a maintainer decision recorded in both plan files; the default stays the plan's `-n 1000`.
- M6 (design review): no stop triggers — `apps/tcpd/`, one `docs/architecture/` line and the plan files; `system/` and `protocol/*` untouched. The `ConnId` widths change inside the daemon only: the wire still carries the same 32-bit opaque token field, `LISTENER_BIT` (defined in `protocol/tcp/src/wire.rs`, unchanged) keeps bit 31, and user space never decodes an id — the plan itself assigns the derived layout to M6. The heap slot table moves 32 `Option<Connection>` behind one `Vec`, keeping `Server` under its pinned 2 KiB; the memory claim stays "~18 KiB per held connection", measured. The maintainer kept the M5 measurement scope; every number in the results file names its suite.

## Milestones

### M0 — pin the behaviour

Edits, all in `apps/tcpd/src/core.rs`, host tests only, no production change:

- New `a_passive_close_keeps_its_slot_for_thirty_seconds`: peer FIN (`Established` to `CloseWait`), owner `close` (FIN out, `CloseWait` to `Closing`), peer ACK of our FIN (`Closing` to `LastAck`): the slot stays owned (`owner_of == Some(1)`), the only deadline is the ACK plus 30 s (`next_deadline() == Some(30_300)` with the ACK at 300), and the slot frees only at the deadline. This is the behaviour M4 flips.
- New `a_syn_on_a_time_wait_four_tuple_draws_nothing`: a bare SYN whose four-tuple matches a `TimeWait` slot, sequence past its `rcv_nxt`, draws no output and no notice and leaves the slot untouched — the plan's "today it is ignored"; M5 gives it the RFC 1122 reuse.
- Strengthened `time_wait_expires_at_thirty_seconds` with `owner_of` assertions around the expiry, so active-close slot retention is explicit and not carried by the deadline alone.
- Already pinned before this milestone, no edit needed: `the_ninth_connect_answers_too_many_connections` (the ninth `connect` fails) and `a_syn_with_no_free_slot_is_ignored` (a SYN with a full table draws nothing).

Gate, every run on head `ebf00f88ce63` with the edits above uncommitted (the gate runs before the commit; the verdicts carry `DIRTY-TREE`):

- `cargo test -p tcpd`: 93 passed, 0 failed. Proves the two new and the strengthened test pass against the unchanged state machine.
- `cargo xtask check` (suite `check`): PASS, exit=0, 227 s. Proves the style, arch, modes and ISA rules and the workspace unit tests still hold.
- `tcp_slirp` and `tcp_listen` on x86_64 (suite `tcp_m0_x86_64`, kernel `target/rosx/release/rosx`): PASS, exit=0, 97 s; both targets ran, one test each, one passed each.
- `tcp_slirp` and `tcp_listen` on x86_32 (suite `tcp_m0_x86_32`, kernel `target/rosx-i486/release/rosx-x86_32`): PASS, exit=0, 94 s; both targets ran, one test each, one passed each.

What it proves: every M0 claim — the passive close keeps its slot 30 s, the active close keeps it 30 s, the ninth `connect` fails, a full-table SYN draws nothing, a `TimeWait` four-tuple SYN draws nothing — is pinned by a host test, and the existing guest behaviour is unchanged on both arches. The "at most 8 new connections per 30 s" figure stays arithmetic from the constants until M3 measures it under load, as the plan assigns. The plan's remaining `Unverified` claims belong to M2, M3 and M6 and are untouched here.

### M1 — `http-protocol`

Edits:

- New crate `protocol/http` (`http-protocol`), `no_std` (host: std), zero dependencies, workspace member via the `protocol/*` glob. It holds the two pure functions the plan names: `parse_request_head` over bytes and `encode_response_head` into a `Vec<u8>`.
- `parse_request_head` returns `Parse`: `Incomplete` (no blank line yet and the buffer is within the limit), `Request { path }`, `BadRequest`, `MethodNotAllowed`. The head ends at the first empty line; a head whose end (or, unterminated, whose buffer) passes `MAX_HEAD_BYTES` = 1024 is `BadRequest`; the request line must be exactly three space-separated fields — a non-empty method, a non-empty path and a version starting `HTTP/1.` — else `BadRequest`; a method other than `GET` is `MethodNotAllowed`. Header lines between the request line and the blank line are skipped and ignored. No request body, no keep-alive, no chunking, as the plan says.
- `encode_response_head` writes `HTTP/1.0 <code> <reason>\r\nContent-Length: <n>\r\nConnection: close\r\n\r\n` for `Status::{Ok, BadRequest, NotFound, MethodNotAllowed}` = 200/400/404/405, with a dependency-free decimal writer (20 digits covers `u64::MAX`).
- `xtask/arch-rules.txt`: the `http-protocol:` line with an empty allow-list — the crate depends on nothing, as the plan says.

Gate:

- `cargo test -p http-protocol`: 6 passed, 0 failed. The tests pin the plan's list: partial head (`a_head_without_its_blank_line_is_incomplete`), oversize head with the 1024/1025 boundary (`a_head_over_one_kib_is_a_bad_request`), bad method (`a_method_other_than_get_is_method_not_allowed`), bad line (`a_malformed_request_line_is_a_bad_request`) and response head bytes for all four statuses (`the_response_head_bytes_are_pinned`), plus the header-skipping grammar (`a_complete_head_yields_its_path_and_ignores_the_headers`).
- `cargo xtask check` (suite `check-m1`): PASS, exit=0, head `df0a1da73c59`, 38 s, DIRTY-TREE (the gate runs before the commit). The first attempt of the same suite failed at check-style on a missing final newline in the two new files; the fix is the friction-log entry below.

What it proves: the HTTP head grammar and response bytes exist as pure, host-tested functions with no dependencies, and the workspace gate accepts the new crate and its rule line. No guest binary uses the crate yet; M2 builds the first user.

### M2 — `httpd`

Edits:

- New app `apps/httpd` (bin-only crate, no lib): `httpd <port> <file>`, x86-only by roster. `serve` connects vfsd once, binds one `TcpListener`, prints `httpd listening on <port>` and then serves one connection at a time: accept, read the head with a 2 s per-read `read_timeout` (an idle peer ends the read, so the loop never wedges), parse with `http_protocol::parse_request_head`, respond and `close`. `GET /` answers the fixed in-memory body `hello from httpd\n` with 200; `GET /file` answers `vfs.read_whole(file)` with 200 (Content-Length from the body), and a missing file with 404; any other path is 404; `BadRequest`/`MethodNotAllowed` map to the same statuses; `Incomplete` answers nothing. One line when listening, nothing per request, as the plan says. Bare `httpd` and `httpd help` render the `usrlib::help::Spec`.
- Registration: `apps/httpd` in the workspace `members`; `httpd` in `xtask/src/arch.rs` `USER_APPS` (52 → 53); `("httpd", Directory::Bin)` in `system/src/boot_disk.rs` `APP_DIRECTORIES` (52 → 53) with the pinned tests updated — `table_carries_fifty_three_apps_with_unique_names` (name and count) and `bin_taxonomy_is_pinned` (`httpd` after `tcp`, table order); the `httpd:` arch-rules line allows `http-protocol tcp-protocol usrlib vfs-protocol`.
- New integration case `tests-integration/tests/tcp_http.rs`: `httpd_serves_the_root_the_file_and_a_404` spawns the forwarded-port session (`requires_ne2k` guard), starts ipd and tcpd, configures the address, launches `/bin/httpd 8080 /bin/cat`, then fetches `/` (byte-exact pinned response), `/file` (200, head/body split on `\r\n\r\n`, `Content-Length` equal to the body, body non-empty) and `/nope` (byte-exact 404).

Gate, every run on head `09cb1fff364d` with the edits above uncommitted (the gate runs before the commit; the verdicts carry `DIRTY-TREE`):

- `cargo test -p system`: 138 passed, 0 failed (after the taxonomy fix below).
- `cargo xtask check` (suite `check-m2`): PASS, exit=0, 79 s. The ISA stage rebuilt both user rosters with 53 apps.
- `tcp_http`, `tcp_listen`, `rom_release` on x86_64 (suite `tcp_m2_x86_64`, kernel `target/rosx/release/rosx`): PASS, exit=0, 120 s; three tests ran, three passed. The new case passed first try.
- Same three on x86_64-mmu (suite `tcp_m2_mmu`, kernel `target/rosx-mmu/release/rosx-x86_64-mmu`): PASS, exit=0, 119 s; three ran, three passed.
- Same three on x86_32 (suite `tcp_m2_x86_32`, kernel `target/rosx-i486/release/rosx-x86_32`): PASS, exit=0, 119 s; three ran, three passed.
- `cargo xtask boot-test` (suite `boot_m2`): PASS, exit=0, 29 s; 26 checkpoints, 0 failures.

What it proves: the `httpd` app serves the three routes through the real tcpd/ipd/slirp chain on all three x86 arches, and the plan's `Unverified` M2 claim — that one more disk app keeps every pinned capacity and free-memory floor — is now verified: the 53-app rosters, the boot-disk listings and the per-arch `rom_release` free-memory floors all hold with the new app, unchanged pins. The first attempt at the gate failed on `bin_taxonomy_is_pinned` (the `/bin` list is pinned in table order); fixed by adding `httpd` after `tcp` and re-running.

### M3 — load test and baseline

Edits:

- New `tests-integration/tests/tcp_load.rs`: five `#[ignore]` cases so no gate runs them, one QEMU boot each, `SERVER_COMMAND` a single value a later design swaps. `limit_probe` runs `ab -n 40 -c {1,8} -s 120` on `/` and `/file`; `client_closes_first` sends 40 sequential requests that `shutdown(Write)` then read, counting answers and 30 s timeouts; `the_file_route_is_byte_identical_to_the_host_elf` compares `/file` bytes against the built `cat` ELF of the current arch; `the_service_survives_stalled_clients` holds K = 1, 4, 16 silent connections then runs `ab -n 40 -c 1 -s 30`; `memory_moves_with_held_connections` reads `mem` idle and with 4 held connections. `require_ab` fails with the decision file's name when `ab` is missing; `run_ab` dumps `ab`'s stderr tail when it prints no summary (the two abort modes below).
- New `plans/tcp-server-groundwork-results.md`: the baseline numbers with commit, command, arch, host CPU and acceleration mode, per the plan's recording rule.

Gate:

- `cargo xtask check` (suite `check-m3`): PASS, exit=0, head `065e43674d0b`, 41 s, DIRTY-TREE.
- The load suite on x86_64 (kernels `target/rosx/release/rosx`): r2 PASS 1139 s, r3 PASS 1140 s, r4 PASS 1154 s — three complete runs, all five cases each. r1 FAILED at its own `require_ab` (the check demanded a zero exit; `ab -h` exits 22); its three non-`ab` cases match the later runs exactly and are noted in the results file. r4 carries the stderr diagnostics the earlier runs lacked.
- The load suite on x86_32 (kernel `target/rosx-i486/release/rosx-x86_32`): r1 PASS 1101 s, r2 PASS 1166 s, r3 PASS 1100 s — three complete runs.
- An earlier baseline series died mid-run with no verdict when the host suspended ~3 h; the four lost runs were relaunched. Friction-log entries below.

What it proves and what it found (full numbers in `plans/tcp-server-groundwork-results.md`): the plan's `Unverified` content claim is resolved — the disk copy of `cat` is byte-identical on both arches. The 8-slot cap does not fail at `-c 1` (40/40 complete, ~0.23 req/s, ~4.2 s per request): the pace keeps new connections at or under the 30 s turnover, so throughput is the ceiling. At `-c 8` the guest or slirp resets connections and `ab` aborts without a summary (`apr_socket_recv: Connection reset by peer (104)`). Client-closes-first answers 36/40 (x86_64) and 38/40 (x86_32) — the passive-close retention M0 pinned, showing as timeouts; M4 moves this row. One silent connection stalls the whole `ab` window (`apr_pollset_poll` timeout 70007) at baseline; mechanism not investigated at M3. Each held connection costs ~20 KiB. All figures are TCG (no `/dev/kvm` access, no `-accel` flag).

### M4 — free the slot after a passive close

Edits, all in `apps/tcpd/src/core.rs`:

- `send_fin`: the passive-close path (`CloseWait`) now moves to `LastAck` instead of `Closing`, so `Closing` serves only the simultaneous-close path again.
- `acknowledge` returns `bool`: the FIN of a `Closing` connection (simultaneous close) now goes to `TimeWait` (was `LastAck`); the ACK of a `LastAck` connection's own FIN frees the slot at once — `drop_queued`, slot cleared, generation bumped, no notice — and the `true` return makes `handle_known` return before `deliver` and `pump` can touch the empty slot. Three earlier bare `return`s became `return false`.
- The M0 pin flips: `a_passive_close_keeps_its_slot_for_thirty_seconds` becomes `a_passive_close_frees_its_slot_on_the_ack_of_its_fin` — after the peer's ACK, `owner_of == None`, `next_deadline() == None`, the stale `ConnId` fails closed on `recv` and `close`. New `a_simultaneous_close_reaches_time_wait`: our FIN out (`FinWait1`), the peer's FIN before its ACK (`Closing`, slot kept), the peer's ACK of our FIN draws one ACK and `TimeWait` with the 30 s deadline, freed at it.

Gate:

- `cargo test -p tcpd`: 94 passed, 0 failed (93 before, one test flipped, one added).
- `cargo xtask check` (suite `check-m4`): PASS, exit=0, head `b0e7f0fd3be3`, 46 s, DIRTY-TREE.
- `tcp_slirp`, `tcp_listen`, `tcp_http` on x86_64 (suite `tcp_m4_x86_64`, disks rebuilt with the new `tcpd`): PASS, exit=0, 160 s; three ran, three passed. Same three on x86_32 (suite `tcp_m4_x86_32`): PASS, exit=0, 159 s; three ran, three passed.
- The client-closes-first load case (suites `closes_m4_x86_64`, `closes_m4_x86_32`, one run each): PASS, 67 s each — **40/40 answered 200, 0 timed out, 2.07 s** on both arches, against the baseline's 36/40 + 4 timeouts + ~145 s (x86_64) and 38/40 + 2 + ~122 s (x86_32). Recorded in `plans/tcp-server-groundwork-results.md`. The first attempt of this pair passed in 0 s without running — the filter sat after the harness `--`, so `--ignored` was read as a filter; relaunch fixed it (friction log).

What it proves: the passive closer's slot frees on the ACK of its FIN, the simultaneous-close path still reaches `TimeWait` with its 30 s, and the guest behaviour the plan predicted — a gain only in the client-closes-first case — is measured on both arches. `ab` lets the server close first, so the limit-probe rows are untouched at this milestone, as the plan says. The plan's `Unverified` slirp half-close forwarding is resolved too: the half-close client got 40/40 answers, so slirp does forward the write-side shutdown.

### M5 — evict TIME_WAIT when the table is full

Edits:

- `apps/tcpd/src/core.rs`: new `evict_time_wait` frees the `TimeWait` slot with the earliest `time_wait_end` (drop queued, clear slot, bump generation — the release pattern), and both slot-taking sites (`connect` and the passive-open path in `answer_listen`) fall back to it when no slot is free; no other state is evicted. `on_segment` gains the RFC 1122 4.2.2.13 four-tuple reuse: a bare SYN matching a `TimeWait` four-tuple whose sequence is past the slot's `rcv_nxt` frees that slot and is answered as a new passive open; anything older or non-SYN still goes to `handle_known`.
- Host tests: the M0 pin `a_syn_on_a_time_wait_four_tuple_draws_nothing` flips to `a_syn_on_a_time_wait_four_tuple_reuses_the_slot` (a full listener-side close → SYN with a fresh sequence → SYN-ACK, stale `ConnId` fails closed on `recv` and `close`, and a second connection completes with a different id); `a_full_table_evicts_the_oldest_time_wait_first` (8 connections closed to staggered `TimeWait` deadlines, the ninth `connect` evicts the earliest and the other seven keep their owners); `eviction_never_touches_a_state_other_than_time_wait` (7 live connections plus one `TimeWait`, the ninth `connect` takes the waiter and no live owner). Harness gains `establish_to` (derives the four-tuple from the emitted SYN, so a test can stagger connections) and `from_peer_to` (explicit destination port).
- `docs/architecture/network-and-ip.md`: the TIME_WAIT clause now carries the eviction rule, the RFC 1122 4.2.2.13 reuse and the fail-closed generation bump, linked to `docs/decisions/tcpd-evicts-time-wait-when-full.md`.
- `tests-integration/tests/tcp_load.rs`: new ignored case `the_matrix_measures_throughput_at_every_concurrency` — `ab -n 1000 -c {1,4,8,16,32,64} -s 60` on `/` and `/file`; the request count is overridable with `ROSX_LOAD_REQUESTS` (default stays the plan's 1000) because the maintainer scoped this milestone's run (below).

Gate:

- `cargo test -p tcpd`: 96 passed, 0 failed (94 before, one test flipped, two added).
- `cargo xtask check` (suite `check-m5`): PASS, exit=0, head `d075918d9a1f`, 43 s, DIRTY-TREE.
- `tcp_slirp`, `tcp_listen`, `tcp_http` on x86_64 (suite `tcp_m5_x86_64`, disks rebuilt with the new `tcpd`): PASS, exit=0, 159 s; three ran, three passed. Same three on x86_32 (suite `tcp_m5_x86_32`): PASS, exit=0, 159 s; three ran, three passed.
- Limit probe, one run per arch (suites `probe_m5_x86_64`, `probe_m5_x86_32`, 87 s each): PASS. `/` `-c 1` jumps from the baseline's 0.23 req/s to 13.66 req/s (x86_64) / 21.02 req/s (x86_32), 40/40; `/file` `-c 1` to 6.05 / 5.06 req/s, 40/40; the `-c 8` RST abort becomes a completed 39/40 or 40/40 benchmark on both arches. Numbers in `plans/tcp-server-groundwork-results.md`.
- First matrix (suite `matrix_m5_x86_64_n64`, PASS, 492 s): the maintainer scoped it to x86_64 at a reduced count — `-n 1000` would run 5–10 h per arch and the host had just suspended again. `ab` rejects a concurrency above the request count, so the first `-n 10` attempt left `-c 16/32/64` invalid (friction log); the recorded matrix runs `ROSX_LOAD_REQUESTS=64`, the smallest count that makes every cell legal. The curve peaks at `-c 4` (52.99 req/s on `/`), falls to 2.14 at `-c 16` with one failure, and `-c 32`/`-c 64` die with slirp/guest RSTs and no summary — exactly the ipd-mailbox phenomenon the plan flags for M6.

What it proves: a full table of `TimeWait` slots no longer blocks `connect` or a passive open, the earliest-expiring waiter goes first, no live connection is touched, an evicted `ConnId` fails closed, and a reused four-tuple draws a fresh passive open per RFC 1122. The baseline's stall — one held connection making the whole benchmark crawl — is gone: the limit probe went from ~0.23 req/s with a 4.2 s per-request pace to 6–21 req/s, and `ab` completes where it once aborted on RST. The `-c 32`/`-c 64` resets stay open for M6, which raises the limits.

### M6 — raise the limits

Edits:

- `apps/tcpd/src/connection.rs`: `MAX_CONNECTIONS` 8 → 32, `MAX_BACKLOG` 4 → 16.
- `apps/tcpd/src/core.rs`: the `ConnId` layout derives from the constant — `CONN_SLOT_BITS = MAX_CONNECTIONS.ilog2()` (5), `CONN_GENERATION_MASK = (1 << (31 - CONN_SLOT_BITS)) - 1` (26 bits), bit 31 stays the wire `LISTENER_BIT`; `slot()` and `generation()` shift by the derived width. The slot table moves to the heap (`slots: Vec<Option<Connection>>`, `generations: Vec<u32>`), so `Server` keeps passing its 2 KiB stack pin.
- Host tests: the id-layout test pins the derivation, the round-trip and that bit 31 stays clear for every slot; the five limit-pinned tests scale symbolically or to the new counts — `a_fifth_pending_syn_is_ignored` becomes `a_seventeenth_pending_syn_is_ignored` (16 pending, 17th ignored), `a_syn_with_no_free_slot_is_ignored` fills 2 pending + 30 outbound, `a_repeated_syn...` fills 16, and both eviction tests run at 32/31+1. `the_ninth_connect_answers_too_many_connections` already used `MAX_CONNECTIONS` and needed no edit.
- `docs/architecture/network-and-ip.md`: the core clause now reads 32 connections with a 16-deep backlog and a heap slot table, and the wire clause carries the derived id layout.

Gate:

- `cargo test -p tcpd`: 97 passed, 0 failed (96 before, one added).
- `cargo xtask check` (suite `check-m6`, the server-size test included): PASS, exit=0, head `b0f1f7c176b0`, 43 s, DIRTY-TREE.
- `tcp_slirp`, `tcp_listen`, `tcp_http` on x86_64 (suite `tcp_m6_x86_64`, disks rebuilt with the new `tcpd`): PASS, exit=0, 160 s; same three on x86_32 (suite `tcp_m6_x86_32`): PASS, exit=0, 159 s.
- Limit probe (suites `probe_m6_x86_64`, `probe_m6_x86_32`, ~80 s each): PASS. The `/` `-c 8` cell — the baseline's RST abort — completes 40/40 with zero failures at 154.64 req/s (x86_64) and 130.06 req/s (x86_32); every probe cell is 40/40 on both arches.
- Stall (suite `stall_m6_x86_64`, PASS, 122 s): K = 1, 4, 16 silent connections each complete `ab -n 40 -c 1 -s 30` with 40/40 and zero failures — 14.26, 8.10 and 1.40 req/s — against the baseline's three 30 s-timeout rounds with no summary.
- Memory (suite `memory_m6_x86_64`, PASS, 71 s): 72 KiB delta for 4 held connections (~18 KiB each), matching the baseline's per-connection cost.
- Matrix (suite `matrix_m6_x86_64_n64`, PASS, 233 s; the maintainer's M5 scope — x86_64, `-n 64`): every cell now completes with a summary. The M5 `-c 32`/`-c 64` RST aborts become 3.24/3.22 req/s with 4–5 failures and 2.01/1.45 req/s with 12–17 failures; `/` peaks at 160.66 req/s at `-c 8`. **No `segment ... not sent` line appears in any M6 log** — the plan's `Unverified` ipd-mailbox worry did not materialise, so that claim resolves negative.

What it proves: the table holds 32 connections with a 16-deep backlog, the id layout still keeps slot and generation apart with bit 31 reserved for the listener bit, and every load phenomenon the baseline recorded — the `-c 8` RST abort, the stall rounds, the `-c 32`/`-c 64` matrix collapses — either completes cleanly or degrades to partial failures instead of aborting. Memory per held connection is unchanged: the buffers still ride the heap per slot.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

- `verify_v`: PASS, exit=0, head `aac32885eaec`, 1937 s — the gate, full integration on both arches and the boot test, on the head that carries M0–M6. The quiet-host check passed before the run (load 0.57). No rerun-failed round was needed: every integration case passed first boot.

## Review round R1

The reviewer's six required findings and one note, each with its fix:

1. **The PR body named the wrong M2 suites** (below the review): `tcp_m2_*` ran `tcp_http`, `tcp_listen` and `rom_release`, not `tcp_slirp`. The body's Verification line is corrected.
2. **The mailbox claim was unmeasured** (`results.md`): `tcpd` prints `segment ... not sent` on the guest console, which `tcp_load.rs` never read, so no suite log could contain the line. Fix: `guest_not_sent_lines` scans `session.content_since` after every probe and matrix cell and prints the count; the probe and the matrix were re-run with it — **0 lines in all 36 matrix cells** (`probe_r1_x86_64`, `matrix_r2_x86_64_a/b/c`, all PASS). The results file's claim now names the measured runs, and the old unmeasured sentence is gone. The reviewer's second half — the results paragraph gave a cause for the failed requests that no check measured — is addressed by the same console evidence plus the recorded spread.
3. **`network-and-ip.md` contradicted itself** on the backlog ("a four-slot backlog each" vs "16-deep"). The first statement now reads sixteen-slot.
4. **The four-tuple reuse fired without a listener** (`core.rs`): a bare SYN on an outbound `TimeWait` four-tuple freed the slot and drew an RST, ending the `TimeWait` of a connection no listener owned. Fix: the reuse condition now requires `find_listener(destination_port).is_some()`; without a listener the SYN falls through to `handle_known` and is ignored, the pre-PR behaviour. New host test `a_bare_syn_on_an_outbound_time_wait_draws_nothing_and_keeps_the_slot` pins it (98 passed, 0 failed).
5. **`http_get` could loop forever** (`tcp_http.rs`): the inner read loop ignored the deadline on `WouldBlock`. Fix: the inner loop checks the deadline and panics with the request path.
6. **The matrix lacked p50/p99 and 3 runs** (`results.md`): `run_ab`'s percentile filter matched one leading space where `ab` prints two, so no run ever logged them. Filter fixed; the matrix re-run **three times** with medians and spread and p50/p99 columns in the results file; the single-run deviation of the M4/M5/M6 probe, stall and memory cases is recorded there, here and in the PR body.
7. **The note** (`httpd`'s per-read 2 s timeout lets a dribbling client hold the turn ~30 min): `docs/todo/httpd-head-total-limit.md` records the total-head-limit follow-up.

Gate and measurements (head `ee3baba4` + these edits uncommitted, DIRTY-TREE verdicts): `check-r1` PASS 42 s; `tcp_slirp`/`tcp_listen`/`tcp_http` PASS on x86_64 (161 s) and x86_32 (160 s) with the new guard and the deadline fix; `probe_r1_x86_64` PASS 79 s; `matrix_r2_x86_64_a/b/c` PASS 232–234 s each. The `verify_v` verdict stays with `aac32885`; this round's commits change `tcpd`, the load test and docs, and carry their own gates above.

## Review round R2

The reviewer's three required findings and one question, on `6b2c9c7b`:

1. **The results file gave causes no check measures, and one named the wrong code path**: the `not sent` count shows only that `send_ip` returned no error, and `tcpd` drops a SYN silently once the 16-deep backlog is full — which `-c 32`/`-c 64` exceed. The `push_holding` attribution was wrong: that FIFO carries data to `tcpd` clients; segments ride `Channel::send_holding`. The paragraph now states only what the scan measured and marks the failure causes `Unverified`; the PR body says the same.
2. **`network-and-ip.md` lacked the new listener condition**: the four-tuple reuse sentence now carries "when a listener holds the destination port", plus the no-listener behaviour R1 added.
3. **The PR body claimed a console scan on x86_32 that never ran**: the 130 req/s figure comes from `probe_m6_x86_32`, which predates the scan. The claim is limited to x86_64.
4. **Question — is CI at `6b2c9c7b` merge evidence although `verify_v` ran on `aac32885` before the `tcpd` change?** No. The plan's V step asks for `cargo xtask verify` on the final head, and `6b2c9c7b` changes `tcpd`, so `verify_v`'s verdict no longer belongs to the head it would evidence. `cargo xtask verify` re-runs on the R2 head (suite `verify_r2`); this round's follow-up commit records the verdict and touches `plans/` only, the convention the plan's own V step and earlier completed plans use.

Result: `verify_r2` PASS, exit=0, head `700fb5a07419`, 1814 s — the gate, full integration on both arches and the boot test on the head that carries R1 and R2. This commit records the verdict and touches `plans/` only.

## Review round R3

One required finding on `ac14afdb`: the PR body's probe line joined the scanned run's zero count to the pre-scan 154.64 req/s figure ("97–155 req/s with 0 console `not sent` lines"). Only `probe_r1_x86_64` ran with the scan, at 97.17 req/s. The body line now attributes the zero count to `probe_r1_x86_64` alone and names `probe_m6_x86_64`/`probe_m6_x86_32` as pre-scan figures. PR body only; no code or results-file change (the results file already attributes every figure to its suite).

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M1 | the first cargo xtask check failed at check-style: the two newly written protocol/http files had no final newline | ENV-TRAP | one 1 s gate run plus the append fix
M2 | cargo test -p system failed first on bin_taxonomy_is_pinned: the /bin roster is pinned in table order and httpd was appended at the end instead of after tcp; the array-length edit also missed the const declaration | MISSING-FACT | one cargo test -p system run plus two small edits
M3 | the first load run failed its own require_ab check: ab -h prints usage to stderr and exits 22, and the check demanded a zero exit; the three non-ab cases produced valid numbers in the same run | MISSING-FACT | one 6-minute load run plus a two-line fix
M3 | the first baseline series died mid-run-3 with no verdict: the host suspended for ~3 hours and killed the background QEMU runs; the remaining four runs were relaunched and all passed | ENV-TRAP | one lost partial run plus a relaunch
M3 | run_ab printed only matched stdout lines, so the first complete runs hid why ab produced no summary for -c 8 and the stall cases; a stderr-tail dump was added and one more x86_64 run captured the causes (RST 104, poll timeout 70007) | MISSING-FACT | one extra 19-minute run
M4 | the first client-closes-first re-run passed in 0 s without running: the test filter sat after the harness -- so --ignored was read as a filter, not an option, and the ignored case was skipped; the filter must precede -- | ENV-TRAP | two 0-second runs plus a relaunch
M5 | the host suspended again mid-milestone (~6.5 h wall-clock gap between the M5 gate and the measurement series); no run was in flight, but the matrix could not run at the plan's -n 1000 in this window | ENV-TRAP | wall-clock gap; matrix scoped by the maintainer instead
M5 | the -n 10 matrix made ab reject -c 16/32/64 outright (concurrency greater than total requests prints usage and exits); the matrix was rerun at -n 64 so every cell is valid | MISSING-FACT | one 2-minute rerun
R1 | run_ab's p50/p99 filter matched one leading space but ab prints two, so no matrix run ever logged the percentiles the review asked for; the filter was fixed and the matrix rerun three times | MISSING-FACT | one filtered-out measurement family plus a 13-minute rerun
R1 | the write tool again dropped the final newline of the new todo file and the pre-commit gate refused the commit; second sighting of the M1 pattern in this plan | ENV-TRAP | one failed hook round-trip
