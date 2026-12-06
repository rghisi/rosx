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

### M2 — IPC manager tests on fakes

(`services()` calls remaining in `ipc/*.rs` tests, with reasons)

### M3 — IRQ delivery port (conditional)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, head SHA, exit code, log path, start/end stamps, stage list, per-arch results)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
