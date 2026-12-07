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

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | `gh pr view 211` fails with the same Projects-classic GraphQL error AGENTS.md documents for `gh pr edit`; viewing needs the REST API too (`gh api repos/rghisi/rosx/pulls/211`) | ENV-TRAP | 0
M1 | first `cargo test -p kernel kstatsd` emitted two `drop_ref` warnings on `drop(cell.borrow())` — `KernelCell::borrow` returns a plain `&T`, so the drops are inert and the warnings-as-errors gate would have failed the check | MISSING-FACT | 1 round (caught by reading the test-build warnings before running the gate)
M2 | first `cargo test -p kernel ipc::` failed: the module-level `use crate::future::Future` in `mailbox_manager` tests went unused once the local fake moved out | TASK | 1 round
