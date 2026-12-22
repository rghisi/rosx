# IPC bug fixes — reproduce, then fix, data object lifetime and message routing bugs

> **Status:** planned (2026-12-22). Written against `main@ce77c9f`. Nothing in this plan is built yet.
> **Origin:** a code reading by the maintainer and the planning session. None of the bugs was reproduced at runtime.
> **Evidence base:** `kernel/src/ipc/{data_manager,ipc_manager,mailbox_manager}.rs`, `usrlib/src/{ipc,input,handle}.rs`, `protocol/*/src/client.rs`, `apps/{ipd,tcpd,vfsd,inputd,threads,bulk}`, `apps/tcpd/src/server.rs`, `tests-integration/`, `docs/architecture/ipc-and-futures.md`. One command was run: `cargo test -p kernel release_by_non_writer -- --test-threads=1` (passes).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. A reader of a data object can release it, so no reply or payload stays charged to a budget after it was read (A1, A3).
B. No payload is freed before its reader has read it (A2, B1b).
C. A reply reaches the code that waits for it: TCP write after a timed-out read (B1) and `read_char` from a spawned task (B2).

No syscall number, wire layout or `system/ipc` layout changes. No new `unsafe`, no new third-party dependency, no change of the 486 floor. One behaviour change of `IpcDataRelease` is approved by the maintainer (2026-12-22): a reader may release. Kernel message routing does not change.

**The rule for every bug:** write the test first and run it on the code without the fix. Record the failing output in the evidence log. If the test does not fail, stop, report it to the maintainer and do not apply that fix.

## Today

- `IpcDataManager::release` refuses every caller but the writer (`NotFound`). The `ata`, `block`, `pci`, `ip`, `net` and `tcp` clients call release on objects they only read, so these calls fail and the error is ignored (**A1**). No user-visible symptom is known: the writer or connection cleanup frees the object later.
- `IpcManager::read_data` decides who can read: not the writer; and either the caller is the connection's client, or the writer is the client. The kernel does not record the server's task.
- `UserDataHandle` releases on `Drop` (`usrlib/src/handle.rs`).
- `vfsd`, `blockd`, `atad`, `pcid`, `ipd`, `ne2kd` and `tcpd` hold a reply object until the same connection sends its next request. A task's budget is 256 KiB and a VFS read reply is up to 64 KiB. The `vfs` client's `drain_data_object` and `usrlib::ipc::receive_data` never release. **Unverified:** four idle connections with one 64 KiB reply each make a fifth read fail with `ServerResource` (**A3**). Settled by M3.
- `Ip::consume_receive` and `Ip::transact` release every sent payload on any incoming message. `ipd` sends no reply to `SendIp`. **Unverified:** a queued `Status` reply or push frees a payload that `ipd` has not read, and `ipd` prints `[IPD] send payload unread` (**A2**). Settled by M4.
- `tcpd`'s `serve_accepted` calls `release_held(owner)` on every request. **Unverified:** after `read_timeout` expires and `Data` arrives, a `write` or `close` frees the object before the client reads it, and the client gets `Transport` (**B1b**). Settled by M5.
- `TcpStream::read_timeout` keeps its receive future parked. `send_chunk` parks a second one. Mailbox waiters are served in order, and `Server::on_send` accepts a send while a receive is pending. **Unverified:** the `Sent` reply completes the old future and `write` never returns (**B1**). Settled by M6.
- `usrlib/src/input.rs` caches one connection in a static. `send_message` routes by `caller == client_task`, so a send from another task lands in the client's own mailbox. `apps/threads` scenario S3 already prints this routing. **Unverified:** `read_char` in a spawned task returns `'\0'` at once (**B2**). Settled by M7.
- `inputd` buffers keys globally (`apps/inputd/src/mux.rs`), not per connection.

## Design

### Release follows the read rule (M2)

One predicate in `IpcManager` answers "may this task read this object". `read_data` and `release_data` both use it (checklist §2). `release_data` accepts the writer, or a task for which the predicate is true. A refusal stays `DataError::NotFound`. `refund` stays on the writer's budget.

Consequence: for an object the server wrote, only the connection's client can release it. For an object the client wrote, any task that holds the token can release it, which is the same set that can read it today. See `docs/decisions/data-release-follows-read-rule.md`.

Servers keep their release on the next request as a fallback. A release of an already released token fails on the generation check and is ignored. `tcpd` is the exception (M5).

### Who releases

A reader releases after it has drained the object. A writer does not release on a signal that does not prove the read.

- `vfs` client and `usrlib::ipc::receive_data`: add the release (M3). A caller of `receive_data` must not read the same message twice. Check `ping`, `pong`, `echo` and `ps`.
- `ipd`: release each `SendIp` payload after `drain_incoming`, on success and on a length mismatch (M4). The `ip` client drops its `outbound` list and hands the handle over with `core::mem::forget` only after `ipc_send` succeeded. On an error path the handle drops and releases.

### TCP write with a pending read (M6)

`TcpStream` holds the read state as one of: none, waiting (future), arrived (decoded reply). `send_chunk` waits on the waiting future if there is one, else on a new receive.

- `Sent`: the write is done. If a read is still outstanding, register a new receive for it.
- `Data` or `Eof` while a read is outstanding: store it as arrived, register a new receive, wait again.
- `Closed`: store it as arrived and return its error. `tcpd` sends one `Closed` for all pending operations.
- `Err`: it is the write's answer (`tcpd` answers a refused `Recv` before it reads the `Send`).

`read` and `read_timeout` consume an arrived reply without a new request. `finish` drains or drops it. The client releases its sent payload only on the reply to that `Send`, never on a `Data` reply. No wire change.

### `read_char` without a shared connection (M7)

`transact` connects, sends, receives and disconnects. The static cache goes away. The boot-time retry loop stays. Cost: two more syscalls per call. `try_read_char` runs in the game frame loops, so M7 measures it.

### The probe app

`apps/ipcprobe`, one subcommand per bug: `a2`, `a3`, `b1`, `b1b`, `b1b-close`, `b2`. It uses the real clients (`Vfs`, `Ip`, `TcpStream`, `Syscall::read_char`), has a `usrlib::help` spec, and prints `IPCPROBE <case> ...` lines that the tests match. Precedent: `leaky`, `waitset`, `threads`. It is registered like `leaky`: workspace `Cargo.toml`, `xtask/src/arch.rs` `USER_APPS`, `system/src/boot_disk.rs` (`Directory::Tests`, `RISCV64_APPS` and its length test), `xtask/arch-rules.txt`. An app name row is not an ABI change.

The tests live in `tests-integration/tests/ipc_bugs.rs`. Add its row to `tests-integration/README.md`. A2, B1 and B1b need `requires_ne2k`.

## Milestones

### M0 — pin the behaviour
Kernel unit tests in `ipc_manager.rs`, all passing on the unchanged code: the client reads a server object; a third task cannot read a server object (`NotReadable`); the server task reads a client object; the writer cannot read its own object; a release by the writer refunds the writer. Search for the existing tests first (`ipc_manager.rs` near line 1000) and add only what is missing.
Gate: `cargo test -p kernel ipc -- --test-threads=1` passes. `cargo xtask check` is green.

### M1 — the probe app and the test file
Add `apps/ipcprobe` with its help spec and no cases yet, register it, add `ipc_bugs.rs` with one case that runs `ipcprobe help`.
Gate: `cargo xtask check` green; `cargo xtask build x86_64` and `cargo xtask build x86_32` succeed; the new case and `boot_and_exit_status` pass on both arches.

### M2 — A1: a reader can release
First add the kernel tests `a_client_releases_a_server_object_it_read` and `a_server_releases_a_client_object_it_read`, and check that they fail. Then implement the predicate. Keep a test that a third task cannot release a server object. Rename or update `release_by_non_writer_is_not_found` to match where the authority now lives. Update `docs/architecture/ipc-and-futures.md` with the release rule as an invariant.
Gate: the two tests fail before and pass after; `cargo xtask check` green.

### M3 — A3: replies are freed when read
Probe `a3`: write a 64 KiB file, open five `Vfs` connections from one task, read 64 KiB on each and keep all five open. Print the result of each read, then delete the file. **Unverified:** the root is writable on each arch; if it is not, mount a RAM volume in the probe.
Then add the release to the `vfs` client and to `receive_data`.
Gate: the case fails before (fifth read `ServerResource`) and passes after; `ipc_bulk`, `ipc_ping`, `ipc_vfs`, `ps_listing`, `ted_edit` pass on both arches.

### M4 — A2: payloads live until ipd reads them
Probe `a2` (test starts `ipd`): connect, `request_status`, sleep 200 ms, `send_ip` a small payload, `receive`, sleep, `status`. The test asserts that the log has no `[IPD] send payload unread`. An unconfigured `ipd` refuses the send after it drained the payload, which prints a different line.
Then change `ipd` and the `ip` client as in Design.
Gate: the case fails before and passes after; `ip_arp_retry`, `ip_inject`, `ip_slirp`, `tcp_slirp` pass on both x86 arches.

### M5 — B1b: tcpd keeps unread data
Host server: accept, wait 1 s, send `early`, keep the socket open. Probe `b1b`: `read_timeout` 500 ms (expects `None`), sleep 4 s, `write`, `read`, print the data. Probe `b1b-close`: `read_timeout`, sleep, `close`, print the result.
Then remove `release_held` from `serve_accepted`. Keep the `DATA_HELD_FRAMES` cap and the release in `forget_owner`.
Gate: both cases fail before (`Transport`) and pass after; `tcp_slirp` passes. The `apps/tcpd` unit tests pass.

### M6 — B1: write after a timed-out read
Host server: accept, send nothing until a line arrives, then send `echo: <line>`. Probe `b1`: `read_timeout` 500 ms, `write`, print `IPCPROBE B1 wrote`, `read`, print the data. Put the reply handling in a pure function or state type and unit-test each arm of Design.
Gate: the case fails before (no `wrote` line within the budget) and passes after; `cargo test -p tcp-protocol` and `tcp_slirp` pass.

### M7 — B2: read_char from a spawned task
Probe `b2`: the main task calls `try_read_char` once, spawns a worker and waits for it. The worker prints `IPCPROBE B2 waiting`, calls `read_char` and prints the character. The test sends one key after `waiting`.
Then change `usrlib/src/input.rs` as in Design. Time 1000 `try_read_char` calls with `Syscall::now` before and after, on both x86 arches, and record both numbers by the benchmark rule of `new-plan-step`. If the call is more than twice as slow, stop and ask the maintainer.
Gate: the case fails before (the worker prints `'\0'` with no key) and passes after; `cargo test -p usrlib`, `ctrl_c`, `shell_background`, `ted_edit` pass on both arches.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head. Also try `ipc_bugs` with `ROSX_ARCH=riscv64`; report the result, or why it did not run.

## Out of scope

- The `usrlib` IPC refactor. M3 and M7 touch `usrlib/src/ipc.rs` and `input.rs`; check for that work before you start and tell the maintainer about an overlap.
- Kernel message routing, including the rejection of sends from a task that is not the client.
- An `ip` client that disconnects before `ipd` reads its payload: `docs/todo/ip-send-lost-on-early-disconnect.md`.
