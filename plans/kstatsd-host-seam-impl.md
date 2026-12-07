# Kstatsd host seam — implementation evidence log

Parent document: `plans/kstatsd-host-seam.md`. Base: `main@bd0a67a`. Running log of every milestone gate: what was run, what it printed, what it proved. Host: 4-core x86_64 Linux. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02), pinned by `rust-toolchain.toml`.

## Decisions taken

- D5 exercised — **part B is dropped.** M0 showed `deliver_irq_event` has exactly one production caller (its own `register_entry` in `subscribe`), no test today, and is reachable only as a plain `fn(u32)` in the `HANDLERS` table; a port parameter would need a shim closure just to keep the registration, and the frame contract the M3 test would pin is already pinned by `system::irq` tests (`event_frames_round_trip_through_event_of`, `source_names_cover_every_irq_with_its_decimal_name`) while the delivery behaviour is pinned by `ipc_manager`'s `deliver_to_service_wakes_parked_accept`. A one-implementation trait with no test value is exactly what D5 says to drop. The free function and `deliver_irq_event` stay as they are.
- The M0 process-table test calls `reply_process_table` through a `#[cfg(test)]` shim (`production_reply_process_table`) so M1's host argument lands in the shim and the test body stays byte-identical across the refactor, keeping the plan's "M0 tests pass unchanged" literal.

## Milestones

### M0 — pin the behaviour

Callers (`rg deliver_irq_event kernel arch`, `rg deliver_to_service kernel arch`):
- `deliver_irq_event` (`platform/interrupt.rs`, private): one production caller — `register_entry(irq, deliver_irq_event, false)` in `subscribe`. Zero tests.
- `ipc::deliver_to_service` (the public free function): three callers — `deliver_irq_event` and the PS/2 keyboard frame in `arch/x86_32/src/interrupts.rs` and `arch/x86_64/src/interrupts.rs`. Zero tests call the free function; the `ipc_manager` tests call the `IpcManager` method directly.
- Decision: part B dropped (see Decisions taken). M3 does not land.

Tests that pin today's daemon behaviour: the four in `kstatsd.rs` (`snapshot_request_is_answered_with_the_encoded_snapshot` and `unknown_op_gets_no_reply` pin `reply_payload`; `snapshot_request_roundtrips_through_the_ipc_manager` pins the wire through the real manager; `reply_to_disconnected_client_is_dropped_without_panic` pins the dead-connection drop) plus the new `process_table_reply_encodes_rows_and_carries_a_data_token`: two live tasks are added, `reply_process_table` answers over a real connection, the client receives a `decode_data_token` reply whose token reads back through `read_data` into an encoded table with the tasks' rows (pid = `GroupId`, `PROCESS_STATE_CREATED`, thread count 1, `mem_bytes` = `group_bytes`). This is the adapter-level twin of M1's fake-driven process-table test.

Tests M2 will move to a recording fake: the 23 `ipc_manager` tests built on `manager_with_ports()`; `deliver_to_service_wakes_parked_accept` keeps the real registry as the adapter test (`FutureRegistryReceiver` delivering through the real registry wakes the parked task). `a_zero_cell_bind_answers_before_the_real_manager_and_registers_nothing` stays as it is — it pins the global manager's zero-cell edge, not the ports.

Gate: `cargo xtask check > /tmp/opencode/m0-check.log 2>&1` → `exit=0`, `==> check: all stages green`. Start 2026-12-06T23:26:16+00:00, end 23:28:05+00:00 (109 s, warm target). `cargo test -p kernel` → `674 passed; 0 failed` (the four prior `kstatsd` tests plus the new one).

### M1 — `KstatsHost` and `serve_one`

`kstatsd.rs` gained the `KstatsHost` trait (eleven methods, the plan's shape), the zero-sized `KernelKstatsHost` forwarding to `kernel()` and `services()`, the `Served { Replied, NoMessage, Ignored }` enum and the host-taking generic `reply_process_table`; `main` is bind + `serve_one` + `pause` on `NoMessage` and contains no `services()` or `kernel()` call. `await_request` collapses `wait::<IpcMessageFuture>` plus `result()` into `Option<Message>`; `PROCESS_TABLE_SECTION` still wraps exactly the row snapshot and the per-row `group_bytes` reads (D6 held). Fake-host tests (8): snapshot turn answers once with the encoded snapshot and the request's conn in event order; unknown op sends nothing; `accept` none yields `NoMessage` without a send; a dropped request is `Ignored`; the process-table turn reads rows once, then `group_bytes` once per row with the row's own `GroupId`, then writes the encoded blob, then sends the `encode_data_token` payload in that event order; a failed `write_table` sends nothing; a connection word carrying `ERROR_BIT` walks no section and sends nothing; an empty table is encoded (header only) and sent. The M0 adapter test passes unchanged — only the `#[cfg(test)]` shim took the host argument.

The file stayed a single module: the plan's ~350-line trigger is read against the production body (≈200 lines); the tests follow the `ipc_manager.rs` (679 lines) precedent rather than splitting `kstatsd/` for a trait, a host and one fake.

Gate: `cargo xtask check > /tmp/opencode/m1-check.log 2>&1` → `exit=0`, `==> check: all stages green`. Start 2026-12-06T23:42:40+00:00, end 23:42:58+00:00 (18 s — incremental on the M0-warmed target; the log shows all stages ran: check-style, check-arch, the x86_32 kernel + 43-app 486-clean audit, the x86_64 kernel + ROM pack, unit tests). Kernel unit tests 682 passed (674 + 8 fake-host tests); the four prior `kstatsd` tests and the M0 adapter test pass unchanged. No baseline moved: `check-style` reports comments, `#[allow]` and unsafe hold.

### M2 — IPC manager tests on fakes

Shared recording fake: `kernel/src/ipc/fake_futures.rs` (`#[cfg(test)] pub(crate) mod`, the `memory/test_blocks.rs` pattern). It implements `ForRegisteringFutures` + `ForSettlingReceives` and records registrations as `(FutureHandle, Box<dyn Future>)` pairs, deliveries and abandons — the shared module won over two copies because `ipc_manager` tests need to look a future up by handle (`registered_future`), which is the helper both files now use; `mailbox_manager.rs` lost its local fake and kept its behaviour tests unchanged except for the pair accessors.

`ipc_manager.rs`: 22 of the 23 `manager_with_ports()` tests moved to `manager()` over `fake_ports()`; `delivered_message` reads the fake (delivery first, then the registered future). Four tests that had inspected the registry directly (`accept_before_connect_delivers_message`, `receive_on_dead_connection_yields_error_future`, `accept_on_unknown_binding_yields_error_future`, `disconnect_drops_queued_envelopes`) now assert on the recorded future's `is_completed`/`result`; `close_connections_of_abandons_parked_receives` asserts the recorded abandon and liveness. One real-registry adapter test kept: `deliver_to_service_wakes_parked_accept` (over `real_ports()`, with `real_delivered_message`) — the `FutureRegistryReceiver` delivering through the real registry and waking the parked task. `a_zero_cell_bind_answers_before_the_real_manager_and_registers_nothing` untouched (global-manager edge by definition).

`services()` calls remaining in `ipc/*.rs` tests: 16, all justified — 2 in `ipc_manager::real_ports()` and 2 in `mailbox_manager::real_ports()` (the real-registry ports), 1 in `real_delivered_message`, 4 in `deliver_to_service_wakes_parked_accept`, 5 in `delivery_makes_the_message_visible_and_wakes_the_waiter` (the two wake-adapter tests reading global services on purpose), 2 in the zero-cell test (global manager). Plus the production `deliver_to_service` entry in `ipc/mod.rs`, kept as decided in M0. The survey's 28 is retired.

Gate: `cargo xtask check > /tmp/opencode/m2-check.log 2>&1` → `exit=0`, `==> check: all stages green`. Start 2026-12-07T00:04:33+00:00, end 00:04:50+00:00. Kernel unit tests 682 passed — no test lost or gained; the moved tests assert the same behaviour through the fake. `check-style` holds with `fake_futures.rs` in `git ls-files`; no baseline moved.

### M3 — IRQ delivery port (conditional)

Did not land. D5 decided it in M0: one production implementation, no test needed it. No `ForDeliveringEvents`, no change to `deliver_irq_event` or the `HANDLERS` table.

### M4 — documentation

`docs/architecture/kstatsd-and-rom.md`: the Design section now names `serve_one`, the `KstatsHost` seam, `KernelKstatsHost` and the `Replied`/`NoMessage`/`Ignored` turn contract, in three sentences inserted before the wire description. The Invariants section is untouched word for word; `calling IpcManager directly` still matches — `KernelKstatsHost` is in-crate pass-through, not a detour. Part B did not land, so `docs/architecture/ipc-and-futures.md` (which names `deliver_to_service`) needed no change: the free function is unchanged. The design checklist's seven review questions are answered in the PR description.

Gate: `cargo xtask check > /tmp/opencode/m4-check.log 2>&1` → `exit=0`, `==> check: all stages green`. Start 2026-12-07T00:07:16+00:00, end 00:07:30+00:00.

### V — merge evidence

Quiet host confirmed before launch: `pgrep -x 'qemu-system-x86'` → 0, load 0.26 on 4 cores. Head under verify: `25bff5bf37b6483f7c1ee3f0c7bddd8727b7c256`.

Command: `date -Is > /tmp/opencode/verify.start; cargo xtask verify > /tmp/opencode/verify.log 2>&1; echo "exit=$?" >> /tmp/opencode/verify.log; date -Is > /tmp/opencode/verify.end` → `exit=0`. Start 2026-12-07T00:10:56+00:00, end 00:17:24+00:00 (6 min 28 s). Verdict from the file, not the tail: 5884 lines, all stages listed in order (gate incl. the 486-clean audit, x86_64 build + boot disk, integration x86_64, x86_32 build + boot disk, integration x86_32, boot-test) closing with `==> verify: gate, build, integration on every arch, and boot-test all green` and `boot-test: 26 checkpoints, 0 failures, 0 skipped`.

Suites that exercise this code, per arch:
- `kstats_mem` — `test result: ok. 2 passed` (x86_64 6.07 s, x86_32 6.23 s): `repeated_mem_runs_report_stable_used_bytes`, `load_run_kill_cycles_do_not_erode_used_memory`.
- `ps_listing` — `test result: ok. 1 passed` (x86_64 2.54 s, x86_32 2.58 s): `ps_listing_cases_share_one_session` — the process-table reply path end to end.
- `rom_release` — `test result: ok. 1 passed` (1.66 s / 1.63 s): parses `mem` output, so the snapshot reply stays pinned.
- `ipc_wake_latency` — `test result: ok. 1 passed` (2.85 s / 2.78 s): the IRQ/PS/2 delivery path with the untouched free function.
- `[IRQGUARD]`: `grep -c 'IRQGUARD' verify.log` → 0. Silent.

The only commit after the verified head is this evidence-log append (plan docs only; no source, no gate surface).

## Review round 1 — four inline comments (head `15732c4` → `d96d82a`..`da1b0f7`)

Summary review 6217163486 ("changes requested") on head `15732c4`, four inline comments. Each fix is one commit naming its comment; the per-fix gates ran captured with stamps, all `exit=0`, `==> check: all stages green`.

1. **4822128555 — the fake gave every process row the same group bytes** (`d96d82a`). `FakeKstatsHost::group_bytes` returns `group.value() * 1000`; `FAKE_GROUP_BYTES`, its assignment in the turn test and its reset in `fake_turn` are gone; the expected rows carry `mem_bytes` 4000 (pid 4) and 5000 (pid 5). `cargo test -p kernel kstatsd` → 13 passed. Mutation check per the comment: making every row read `rows[0].group` fails the turn test (`left: [4, 4], right: [4, 5]`, `/tmp/opencode/review1-mutation.log`); the mutation was reverted and not committed. Gate `/tmp/opencode/r1-check.log`, 09:25:28 → 09:25:45.
2. **4822128560 — no check pinned the section** (`f1b7e7b`). The comment's preferred option: `IrqCell` gains `#[cfg(test)] pub(crate) fn is_held()`; the fake records `PROCESS_TABLE_SECTION.is_held()` at `process_rows`, `group_bytes`, `write_table` and `send`; the turn test asserts `[true, true, true, false, false]` — the row snapshot and both `group_bytes` reads under the section, write and send after it. `unsafe` and comment counts unchanged, no baseline moved. Gate `/tmp/opencode/r2-check.log`, 09:26:53 → 09:27:10.
3. **4822128566 — nothing pinned the 256-entry limit** (in `da1b0f7`; a broad `git add` swept it into the fix-4 commit, whose message names only 4822128570 — noted here and in the thread reply). New test `oversized_process_table_is_ignored_without_write_or_send`: 257 rows → `Served::Ignored` with no write and no send; 256 rows → `Served::Replied` with a blob of `process_table_bytes_for(MAX_PROCESS_ENTRIES)` bytes. kstatsd tests: 14. Gate `/tmp/opencode/r3-check.log`, 09:28:02 → 09:28:19.
4. **4822128570 — the shared fake let state leak across tests** (`da1b0f7`). `fake_futures` gains `reset_fakes()`, clearing `FAKE_LIVE`, `FAKE_REGISTERED`, `FAKE_DELIVERED` and `FAKE_ABANDONED` but not `FAKE_NEXT_INDEX` (handles stay unique across the run); `manager()` in `ipc_manager` and `fake_manager()` in `mailbox_manager` call it first. No test builds two managers, so these two call sites cover every fake-based test. The 68 `ipc::` tests pass under five shuffle seeds (3, 7, 11, 42, 2026; `/tmp/opencode/review4-shuf-*.log`; the flag form is `cargo test -- -Z unstable-options --shuffle --shuffle-seed N`). Gate `/tmp/opencode/r4-check.log`, 09:29:40 → 09:29:57.

**Full-suite shuffle flake, pre-existing.** The 683-test suite under `--shuffle --shuffle-seed 1` fails `platform::interrupt::tests::dispatch_of_subscribed_irq_stays_masked_for_the_driver` on `da1b0f7` ("KernelServices not initialized", `kernel_services.rs:138`), and seed 1 passes on `origin/main` `bd0a67a`. The test itself is the order dependency, not the PR's code: it dispatches a subscribed line, so `deliver_irq_event` reaches `services()`, and it never calls `kernel_services::init()` — run alone it fails identically on `bd0a67a`; the default alphabetical run passes only because an earlier test fills the `OnceLock`. The PR's nine new tests changed which tests seed 1 puts first. Recorded in `docs/todo/interrupt-dispatch-test-needs-kernel-services-init.md`; the same commit updates `docs/todo/mailbox-fake-state-single-cell.md`, whose file pointer moved to `fake_futures.rs` in M2. (The first probe ran against a stale `origin/main` ref and was inconclusive until a fetch; lesson: fetch before probing across refs.)

**The review's second shuffle note.** The review mentioned `memory::free_list_allocator::tests::is_live_payload_finds_plain_and_backed_blocks_only_while_live` failing under its seed-1 run. Probed on the reviewed head `15732c4`: a full single-threaded shuffled run is green (682 passed, that test among them), and the test passes alone; it fails only in runs without `--test-threads=1`, where the suite is unsound in parallel wholesale — the same multithreaded probe instead died mid-run with SIGSEGV on a different test. The suite mutates shared statics, so `--test-threads=1` is a precondition of any shuffled verdict; recorded with the fix proposal in the same todo file.

**Merge evidence at the review head.** Quiet host confirmed before launch: `pgrep -x 'qemu-system-x86'` → 0, load 0.76 on 4 cores, no cargo running. Head under verify: `675131298601d5e98f5e6e22c99d814a2c625272` — this run supersedes the `25bff5b` verdict, which belongs to the pre-review head. Command: `date -Is > /tmp/opencode/verify2.start; cargo xtask verify > /tmp/opencode/verify2.log 2>&1; echo "exit=$?" >> /tmp/opencode/verify2.log; date -Is > /tmp/opencode/verify2.end` → **exit=0**. Start 2026-12-07T09:38:50+00:00, end 09:44:25+00:00 (5 min 35 s, warm). Verdict from the file: 5846 lines closing with `==> verify: gate, build, integration on every arch, and boot-test all green` and `==> boot-test: 26 checkpoints, 0 failures, 0 skipped`. Per-arch windows: **2148 passed, 0 failed on each** (101 result lines per arch; the window includes the kernel unit binary, now 683 — 2148 = 1465 integration + 683 unit). Suites that exercise this code, x86_64 / x86_32: `kstats_mem` 2 passed (6.06 s / 6.13 s), `ps_listing` 1 passed (2.62 s / 2.55 s), `rom_release` 1 passed (1.64 s / 1.61 s), `ipc_wake_latency` 1 passed (2.84 s / 2.78 s). `[IRQGUARD]`: `grep -c 'IRQGUARD' verify2.log` → 0. Silent.

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | `gh pr view 211` fails with the same Projects-classic GraphQL error AGENTS.md documents for `gh pr edit`; viewing needs the REST API too (`gh api repos/rghisi/rosx/pulls/211`) | ENV-TRAP | 0
M1 | first `cargo test -p kernel kstatsd` emitted two `drop_ref` warnings on `drop(cell.borrow())` — `KernelCell::borrow` returns a plain `&T`, so the drops are inert and the warnings-as-errors gate would have failed the check | MISSING-FACT | 1 round (caught by reading the test-build warnings before running the gate)
M2 | first `cargo test -p kernel ipc::` failed: the module-level `use crate::future::Future` in `mailbox_manager` tests went unused once the local fake moved out | TASK | 1 round
R1 | three failed invocations before the shuffle worked: `--seed` is not an option (it is `--shuffle-seed`) and `-Z unstable-options` only reaches libtest when placed after `--` | ENV-TRAP | 3 rounds (the working form is in the fix-4 commit message)
R1 | the broad `git add -A` staged for fix 4 also swept fix 3's pending kstatsd test into `da1b0f7`, whose message names only 4822128570; no check ties a message to its staged files | UNGUARDED | 1 log and thread note
R1 | the first cross-ref flake probe ran against a stale `origin/main` ref (pre-#210) and proved nothing; needed a fetch and a full re-run | MISSING-FACT | 1 round
R1 | the multithreaded probe of the seed-1 failure timed out the foreground (kernel rebuild at the head switch) and was relaunched detached | ENV-TRAP | 1 round
