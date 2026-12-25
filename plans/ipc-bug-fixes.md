# IPC bug fixes — reproduce, then fix, data object lifetime and message routing bugs

> **Status:** all milestones are built (2026-12-23): M0–M7, V, the amendment (M8, M9) and the second V run. M0–M7 were written against `main@ce77c9f`; M8 and M9 against the PR head `0b1f4e3`. The impl log holds the evidence per milestone.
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

---

# Amendment (2026-12-23): two tasks on one pipe (M8) and the piped-write benchmark (M9)

Read this whole section first. It is complete: you need no other conversation. It replaces nothing above, except the items under **Changed by this amendment**.

The maintainer asked for both fixes on 2026-12-23. For M8 he chose back pressure by retry: a send answers at once whether it was accepted, and `usrlib` waits and sends again. There is no writer queue and no blocking send. Do not add either one. He also set `RING_BYTES` to 1024 (M8 step 0). That approves the change of this number in `system`.

**Order of work:** merge `origin/main` into the branch first (it has `df3eca8`, a syscall argument change), run `cargo xtask check`, then M8, M9 and V.

## Changed by this amendment

- M8 completes `docs/todo/stdio-swallows-busy-when-two-tasks-share-a-pipe.md`. Delete that file in the M8 commit. The todo says that each fix changes a visible API. A retry inside `usrlib::stdio` changes none.
- M9 voids the `b3-bench` numbers in the impl log and the PR body.
- The verify verdicts in the impl log are older than M8. `plan-status.sh` sees an old `PASS` line and can print `NEXT: finish`. Run V again after M8 and M9.

## Today (measured at `0b1f4e3`, QEMU, one host)

**Two writers lose output.** A probe ran `ipcprobe b4 | ipcprobe b4-slow` on x86_64: two tasks print 500 lines each, and the reader waits 500 ms. In three of three runs one task delivered only 82 or 83 lines. `PipeTable::write` answers `Busy` while another write is parked, and `usrlib::stdio` discards that error.

**Short writes split lines.** `write` pushes `min(len, room)`. The other task can write before the client sends the rest. A prototype with only a queue delivered all 25780 bytes, but split one line in some runs.

**The M8 design was tried once.** A throwaway prototype of the design below passed the probe with all 25780 bytes, in three runs on x86_64 and three on x86_32, and the `pipes` suite passed. Only `a_parked_write_wakes_with_what_fits_…` failed among the existing `kpiped` tests, as expected. The prototype had none of the new tests and no `Close` retry. It is not committed.

**The benchmark has no reader.** `wc` has no `-l` option. `ipcprobe b3-bench | wc -l` prints `wc cannot read -l: Vfs(InvalidPath)`, and `wc` exits without a read. The test checks only for ` ms`, so it passes. With `| wc` the output ends with `500 2000 13390`.

## Design (M8)

The pipe must give back pressure with one parked write per pipe. `kpiped` keeps that one slot and its `Busy` answer. A writer that is refused keeps its own bytes, waits, and sends again. No kernel memory grows with the number of writers.

`system::pipe`, the wire and the system calls do not change. No public `usrlib` item changes. Add no comment and no `unsafe`.

Two answers mean "not accepted", and both mean that nothing was consumed:

- `kpiped` answers `Error(ERROR_BUSY)` to a `Write` or `WriteBulk`, because another write is parked.
- `ipc_send` returns `IpcSendError::ConnectionCongested`, because the `kpiped` mailbox (`MAILBOX_DEPTH`, 32) is full.

**`kernel/src/kpiped.rs`: a write is whole or parked, never short.** The single slot `parked_write` stays.

`write(conn, id, bytes)`, in this order:

1. Unknown id: `NoSuchPipe`.
2. A write is parked: `Busy`. Do not change `writer_conn`.
3. Set `writer_conn = conn`.
4. Reader closed: `BrokenPipe`.
5. Cut `bytes` to at most `RING_BYTES`, so that a parked write always fits an empty ring.
6. `bytes.len() > room`: park the write and reply nothing.
7. Else push all bytes, answer `Wrote(len)`, and wake a parked read as today.

`read`: as today, but after `take`, push the parked write only if **all** its bytes fit. Else it stays parked.

This keeps one rule: *a parked write implies a ring that is not empty*. So a parked read and a parked write never exist together. `close` and `peer_died` do not change.

**`usrlib/src/stdio.rs`: retry.**

- Add `Reply::NotAccepted` to the crate-internal `Reply` enum. `KernelTransport::transact` returns it when `ipc_send` returns `ConnectionCongested`. Every other send error stays `StdioError::Transport`. Do not add a `StdioError` variant.
- Add `fn wait(&mut self, attempt: u32)` to the `Transport` trait.
- Add a pure `fn backoff_ms(attempt: u32) -> u64`: 0 for attempt 0, then 1, 2, 4, 8, and 8 for each later attempt. `KernelTransport::wait` calls `Syscall::task_yield` for 0 and `Syscall::sleep` for the others.
- `write_bytes`: on `NotAccepted` or `Error(ERROR_BUSY)`, call `wait`, count the attempt, and send the same bytes again. Do not advance `offset`. Set the count to 0 after each `Wrote`. The loop already stores and releases a bulk object on each pass. Keep that, because `kpiped` reads a data object only once.
- `read_bytes`: retry on `NotAccepted` only. `Busy` on a read stays an error.
- `close_end`: send `Close` again while `ipc_send` returns `ConnectionCongested`, with the same waits. A lost `Close` leaves the other end open. This path must stay free of allocations.

There is no attempt limit. A writer waits as long as a blocked writer does today. A closed reader ends the loop with `BrokenPipe`.

**Accepted limits.** The maintainer accepts polling in place of a notification: a notification only moves the list of writers to another place, and that list needs a bound too. The retry gives no order. A later writer can take the free slot first, so one writer can wait a long time. It loses no data. A parked write is sure to complete.

**Throughput.** A large write now waits for room for all its bytes. A write of `RING_BYTES` waits for an empty ring. M8 measures the effect.

## Milestones (amendment)

For each milestone follow `.claude/skills/new-plan-step/SKILL.md`: gate, impl log entry, commit, push. Name the milestone in the commit subject. The integration cases use the harness that `xtask-verify` and `qemu-integration-debugging` describe. The kernel paths are `target/rosx/release/rosx` (x86_64) and `target/rosx-i486/release/rosx-x86_32` (x86_32, with `ROSX_ARCH=x86_32`). Run `cargo xtask build <arch>` first.

### M8 — a refused writer waits and sends again

**Step 0: the ring is 1024 bytes, in its own commit.** In `system/src/pipe.rs` set `RING_BYTES` to 1024. In `docs/architecture/pipes.md` change `RING_BYTES` (4096) to (1024). Add `docs/decisions/pipe-ring-is-1-kib.md` (`status: decided`) with the question, the choice, the alternatives 4096 and 512, and these measurements. `revisit-when`: a bulk pipe is too slow in real use, or a program needs unsplit writes above 1024 bytes.

The numbers come from one QEMU host, with a temporary probe: an 8 MB bulk transfer in 4096-byte calls, median of 4 runs.

| `RING_BYTES` | x86_64 | x86_32 | Ring memory with 16 pipes |
|---|---|---|---|
| 512 | 4.2 MB/s | 3.1 MB/s | 8 KiB |
| 1024 | 6.8 MB/s | 5.5 MB/s | 16 KiB |
| 4096 | 24 MB/s | 22 MB/s | 64 KiB |

500 short lines (about 27 bytes each) took the same time, within noise, from 32 bytes up. A slower bulk transfer is accepted: do not treat it as a regression. A write above 1024 bytes can now be split by another writer.

At 1024, `cargo xtask check` passed, and `pipes`, `ipc_bugs`, `shell_background` and `shell_single_shots` passed on both x86 arches. riscv64 was not run.

**Step 1: the probe and the integration case, before the fix.** In `apps/ipcprobe/src/main.rs` add two `help::Command` rows (`b4`, usage `run as: ipcprobe b4 | ipcprobe b4-slow`; `b4-slow`, the reader of `b4`), two match arms and:

```rust
const B4_LINES: usize = 500;
const B4_READER_DELAY_MS: u64 = 500;
const B4_MAIN_PREFIX: &str = "IPCPROBE B4 main line ";
const B4_WORKER_PREFIX: &str = "IPCPROBE B4 work line ";

fn b4() {
    let Some(worker) = Syscall::spawn(b4_worker as *const () as usize) else {
        println!("IPCPROBE B4 spawn failed");
        return;
    };
    for index in 0..B4_LINES {
        println!("{B4_MAIN_PREFIX}{index}");
    }
    Syscall::wait_future(worker);
}

fn b4_worker() {
    for index in 0..B4_LINES {
        println!("{B4_WORKER_PREFIX}{index}");
    }
}

fn b4_slow() {
    if let Some(timer) = Syscall::timer_start(B4_READER_DELAY_MS) {
        Syscall::wait_future(timer);
    }
    let mut chunk = [0u8; 4096];
    let mut all = alloc::vec::Vec::new();
    loop {
        match usrlib::stdio::read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => all.extend_from_slice(&chunk[..count]),
            Err(error) => {
                println!("IPCPROBE B4 read failed: {:?}", error);
                return;
            }
        }
    }
    let whole = |prefix: &str| {
        all.split(|byte| *byte == b'\n')
            .filter_map(|line| core::str::from_utf8(line).ok())
            .filter_map(|line| line.strip_prefix(prefix))
            .filter(|rest| rest.parse::<usize>().is_ok())
            .count()
    };
    println!(
        "IPCPROBE B4 main {} worker {} bytes {}",
        whole(B4_MAIN_PREFIX),
        whole(B4_WORKER_PREFIX),
        all.len()
    );
}
```

In `tests-integration/tests/ipc_bugs.rs` add `b4_two_tasks_writing_one_pipe_lose_nothing`, shaped like `b3_a_spawned_task_prints_into_the_pipe`. Send `ipcprobe b4 | ipcprobe b4-slow` and assert that the report contains `IPCPROBE B4 main 500 worker 500 bytes 25780`. Run it on x86_64 and record the failing output. **If it passes before the fix, stop and ask the maintainer.**

**Step 2: unit tests, before the fix.**

In `kpiped.rs`:

| Test | Expected behaviour |
|---|---|
| `a_write_that_does_not_fit_parks_until_it_fits_whole` (new) | Room 10, write 12: no reply. `read` max 1: data only. `read` max 1: data and `Wrote(12)`. |
| `a_parked_write_wakes_with_what_fits_…` (rename to `a_parked_write_wakes_only_when_all_its_bytes_fit`) | Full ring, write 30: `read` max 10 gives data only. `read` max 20 gives data and `Wrote(30)`. |
| `a_short_write_does_not_pass_a_parked_one` (new) | Room 10, write 12 parks, then write 1 gets `Busy`. |
| `a_busy_write_leaves_the_parked_connection` (new, can pass before) | `peer_died` of the refused connection does not close the writer end. |

The other tests pass without a change. If one does not, find the cause before you edit it.

In the test module of `stdio.rs`, start with `a_busy_write_is_sent_again`: queue `Error(ERROR_BUSY)` then `Wrote(6)`, expect `Ok(())` and two equal requests. It fails before the fix with `Protocol`. Then add, with the new trait items (they do not compile before the fix):

| Test | Expected behaviour |
|---|---|
| `a_send_that_was_not_accepted_is_sent_again` | As above with `NotAccepted`. |
| `a_busy_bulk_write_stores_and_releases_the_bytes_on_each_attempt` | Two stored objects, two releases. |
| `the_attempt_count_starts_again_after_progress` | The recorded waits restart at 0 after a `Wrote`. |
| `a_broken_pipe_after_busy_ends_the_write` | `Err(BrokenPipe)` after one wait. |
| `a_read_that_was_not_accepted_is_sent_again` | The data arrives on the second request. |
| `the_backoff_grows_to_its_limit` | Attempts 0 to 6 give 0, 1, 2, 4, 8, 8, 8. |

No host test reaches `close_end`, because it calls `Syscall` directly. Say so in the impl log.

**Step 3: implement the design.** Then run step 1 and step 2 again. All must pass. Run the integration case three times on x86_64 and once on x86_32.

**Step 4: documents, same commit.**

- `docs/architecture/pipes.md`: keep "one parked read and one parked write". Add that `Busy` on a write means "not taken" and that `usrlib::stdio` sends again. Replace "`Write` accepts `min(len, room)`" with the whole-or-parked rule. Add the retry to the `usrlib::stdio` invariant and design paragraph. Update the paragraph that begins "Backpressure".
- Add `docs/decisions/pipe-back-pressure-by-retry.md` (`status: decided`): the question, this design, and the three rejected options (a writer queue in `kpiped`: kernel memory grows; a blocking send: it can block for other causes, such as a dead receiver; a notification: it moves the list and still needs a bound). Add the limits: polling and no order. `revisit-when`: polling shows in a measurement, or a writer is seen to starve.
- Delete the todo file.

**Step 5: throughput.** Run `bench pipe_path` (see `bench help`) on the step 0 commit and on the M8 head (both with the 1024-byte ring), on x86_64 and x86_32, 5 runs each. Record medians, SHAs and the difference in the impl log and the PR body. If a shape is more than twice as slow, stop and ask the maintainer.

Gate: the new case and the tests that can run before the fix failed before and pass after; `cargo test -p kernel -- --test-threads=1`; `cargo test -p usrlib`; `cargo xtask check`; `ipc_bugs`, `pipes`, `shell_background` and `ctrl_c` pass on both x86 arches. A larger `ipcprobe` can move the riscv64 `rom_release` pin; if V fails there, follow `docs/decisions/ipcprobe-free-pin-repin.md`.

### M9 — the piped-write benchmark has a reader

**Step 1: make the test strict.** In `b3_bench_completes_its_piped_lines` also assert that the report contains `500 2000 13390`. Run it with the old command and record the failure.

**Step 2: fix the command.** Replace `ipcprobe b3-bench | wc -l` with `ipcprobe b3-bench | wc` in the test and in the `b3-bench` usage string. Run the test again: it must pass.

**Step 3: measure again**, after M8, so the numbers describe the merged code. The baseline is the tree before the stdio fix, `5bf6613`, with the probe of `a8ae33c`:

```bash
git worktree add --detach ../b3-base 5bf6613 && cd ../b3-base
git checkout a8ae33c -- apps/ipcprobe tests-integration/tests/ipc_bugs.rs
sed -i 's/b3-bench | wc -l/b3-bench | wc/' tests-integration/tests/ipc_bugs.rs
sed -i 's/RING_BYTES: usize = 4096;/RING_BYTES: usize = 1024;/' system/src/pipe.rs   # same ring as the new tree
cargo xtask build x86_64 && cargo xtask build x86_32
ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=$PWD/target/rosx/release/rosx \
  cargo test -p tests-integration --test ipc_bugs b3_bench -- --test-threads=1 --nocapture
ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=$PWD/target/rosx-i486/release/rosx-x86_32 \
  cargo test -p tests-integration --test ipc_bugs b3_bench -- --test-threads=1 --nocapture
```

Do not set `CARGO_TARGET_DIR`. Run each test command 5 times. Do the same on your M8 head. Remove the worktree after.

For comparison only, on the planning host: baseline 60, 60, 70, 60, 60 ms (x86_64) and 60, 60, 70, 70, 60 ms (x86_32); head `0b1f4e3` 80 to 90 ms (x86_64, 3 runs). Measure both trees on your own host.

**Step 4: record.** In the impl log add the new table with values, SHAs and percent. Mark the old `b3-bench` table as void, with the reason. Replace the numbers in the PR body through the `pr-description` skill. If `b3` is more than twice as slow as the baseline, stop and ask the maintainer. If it is more than 5% slower, write the `WARNING: threshold exceeded:` line of `new-plan-step`.

Gate: the strict test failed with `wc -l` and passes with `wc`; `cargo xtask check`.

### V (again) — merge evidence

Run `cargo xtask verify` through `xtask-verify` on the final head. Write the verdict lines in the V section of the impl log. Update the PR body: commits table, semantics (the retry and the whole write), verification, benchmarks. Answer the review threads on the todo file and on the benchmark with the commit SHAs. Do not resolve them.
