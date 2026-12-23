# IPC bug fixes — reproduce, then fix, data object lifetime and message routing bugs

> **Status:** M0–M7 and V are built. M8, M9 and a new V run are planned (2026-12-23, amendment after PR #248 review round 3). M0–M7 were written against `main@ce77c9f`; M8 and M9 against the PR head `0b1f4e3`.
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

The maintainer asked for both fixes on 2026-12-23. That request approves one invariant change in `docs/architecture/pipes.md`: `kpiped` queues parked writes. He also requires that a writer with no room waits, and does not get `Busy`. The atomic write and the rule of one parked write per connection are choices of this plan.

## Changed by this amendment

- M8 completes `docs/todo/stdio-swallows-busy-when-two-tasks-share-a-pipe.md`. Delete that file in the M8 commit. The todo says that each fix changes a visible API. That is wrong for a queue inside `PipeTable`.
- M9 voids the `b3-bench` numbers in the impl log and the PR body.
- The verify verdicts in the impl log are older than M8. `plan-status.sh` sees an old `PASS` line and can print `NEXT: finish`. Run V again after M8 and M9.

## Today (measured at `0b1f4e3`, QEMU, one host)

**Two writers lose output.** A probe ran `ipcprobe b4 | ipcprobe b4-slow` on x86_64: two tasks print 500 lines each, and the reader waits 500 ms. In three of three runs one task delivered only 82 or 83 lines. `PipeTable::write` answers `Busy` while another write is parked, and `usrlib::stdio` discards that error.

**Short writes split lines.** `write` pushes `min(len, room)`. The other task can write before the client sends the rest. A prototype with only a queue delivered all 25780 bytes, but split one line in some runs.

**The benchmark has no reader.** `wc` has no `-l` option. `ipcprobe b3-bench | wc -l` prints `wc cannot read -l: Vfs(InvalidPath)`, and `wc` exits without a read. The test checks only for ` ms`, so it passes. With `| wc` the output ends with `500 2000 13390`.

## Design (M8)

All changes are in `kernel/src/kpiped.rs`. `system::pipe`, `usrlib::stdio` and the wire do not change. Add no comment and no `unsafe`. `VecDeque` comes from `alloc::collections`.

- `Slot::parked_write` becomes `VecDeque<ParkedWrite>`.
- The queue has no length limit of its own. One connection can have at most one parked write, across all pipes.
- Add one function that drains the queue. While the front entry fits whole in `room`: pop it, push all its bytes, emit `Wrote(len)` to its connection. Stop at the first entry that does not fit. No entry passes another.

**`write(conn, id, bytes)`**, in this order:

1. Unknown id: `NoSuchPipe`.
2. Cut `bytes` to at most `RING_BYTES`, so that a parked write always fits an empty ring.
3. Reader closed: set `writer_conn = conn`, answer `BrokenPipe`.
4. `must_wait` = the queue is not empty, or `bytes.len() > room`.
5. `must_wait` and `conn` already has a parked write in any slot: answer `Busy`. Do not change `writer_conn`.
6. Set `writer_conn = conn`.
7. `must_wait`: push to the back of the queue and reply nothing.
8. Else push all bytes, answer `Wrote(len)`, and wake a parked read as today.

A write is thus whole or parked. `Wrote` always carries the full length. The client loop over a partial `Wrote` stays, because the wire permits it.

**`read`:** as today, but after `take` call the drain function. The data reply goes first, then the `Wrote` replies.

This keeps one rule: *a queue that is not empty implies a ring that is not empty*. So a parked read and a parked write never exist together, and `Eof` never skips queued bytes.

**`close`:** `END_READER` answers `BrokenPipe` to every queued writer and empties the queue. `END_WRITER` does not change: queued bytes stay and drain later.

**`peer_died(conn)`:**

- A slot is affected when `conn` is its `reader_conn`, its `writer_conn`, or the connection of a queued entry.
- Dead reader: as `END_READER`.
- Then remove each queued entry of `conn`. Its bytes are dropped.
- If `writer_conn == conn` **and the queue is now empty**: close the writer end and wake a parked read, as today.
- Else, if you removed an entry, call the drain function.

The queue condition matters. Another writer that still waits is possibly alive. If it is dead too, its `Wrote` reply fails when the queue drains, and `peer_died` closes the end then.

**Back pressure.** A writer with no room waits for its reply, for any number of writers. A normal client sends one write and waits, so it never gets `Busy`. Only a client that sends a second write without a wait gets it.

**Cost.** The kernel allows 1024 connections (`ARENA_MAX_SLOTS`), so the queues hold at most 1024 entries in total. The worst case is 1024 × 4 KiB = 4 MiB of kernel heap, and only a hostile program reaches it. A queue that holds the data token and copies the bytes later is smaller. It is not part of M8.

**One limit remains.** The mailbox of the `kpiped` binding holds 32 messages (`MAILBOX_DEPTH`). A send to a full mailbox fails with `ConnectionCongested`, and `usrlib::stdio` discards the error. More than 32 writers that send before `kpiped` runs can thus lose output. **Unverified:** found by reading the code. M8 records it in a todo file and does not fix it.

**Throughput.** A large write now waits for room for all its bytes. A 4096-byte write waits for an empty ring. M8 measures the effect.

## Milestones (amendment)

For each milestone follow `.claude/skills/new-plan-step/SKILL.md`: gate, impl log entry, commit, push. Name the milestone in the commit subject. The integration cases use the harness that `xtask-verify` and `qemu-integration-debugging` describe. The kernel paths are `target/rosx/release/rosx` (x86_64) and `target/rosx-i486/release/rosx-x86_32` (x86_32, with `ROSX_ARCH=x86_32`). Run `cargo xtask build <arch>` first.

### M8 — a second writer waits, and a write is whole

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

**Step 2: unit tests, before the fix**, in the test module of `kpiped.rs`. Give each parked write its own connection constant.

| Test | Expected behaviour |
|---|---|
| `write_into_a_full_ring_parks_and_a_later_read_wakes_it` (change) | The second write parks too. `read` max 20 gives data, then `Wrote(1)` to each writer in order. |
| `write_beyond_the_room_…` (rename to `a_write_that_does_not_fit_parks_until_it_fits_whole`) | Room 10, write 12: no reply. `read` max 1: data only. `read` max 1: data and `Wrote(12)`. |
| `a_parked_write_wakes_with_what_fits_…` (rename to `a_parked_write_wakes_only_when_all_its_bytes_fit`) | Full ring, write 30: `read` max 10 gives data only. `read` max 20 gives data and `Wrote(30)`. |
| `a_short_write_does_not_pass_a_queued_one` | Room 10, write 12 parks, then write 1 parks too. |
| `many_writers_all_wait_and_none_gets_busy` | Full ring, 40 writes of 1 byte on 40 connections: no reply. One large `read` answers 40 `Wrote(1)` in arrival order. |
| `a_second_parked_write_on_one_connection_answers_busy` | A parked write, then a second write on the same connection, to the same pipe and to another full pipe: each gets `Busy`, and `writer_conn` does not change. |
| `closing_the_reader_answers_broken_pipe_to_every_queued_writer` | Two queued writers, two `BrokenPipe` replies. |
| `peer_died_drops_a_queued_write_and_keeps_the_end_open_for_the_others` | Queue A then B, `peer_died(A)`: the next read gives `Wrote` to B only, and the writer end stays open. |
| `closing_the_writer_keeps_queued_bytes` | Full ring, queue 2 bytes, close the writer: the reads give the ring, then the 2 bytes, then `Eof`. |
| `peer_died_closes_the_writer_end_when_the_parked_write_used_a_later_connection` (change) | The dead writer's bytes are dropped: the drain read gives no `Wrote`, and the next read gives `Eof`. |

**Step 3: implement the design.** Then run step 1 and step 2 again. All must pass. Run the integration case three times on x86_64 and once on x86_32.

**Step 4: documents, same commit.**

- `docs/architecture/pipes.md`: rewrite the invariant "One parked read and one parked write per pipe…" (one parked read; a FIFO of parked writes, at most one per connection; `Busy` only for a second one on the same connection; a write is whole or parked, never short). In the `Close` invariant write "every queued write". Update the two design paragraphs that begin "Each pipe is one slot" and "Backpressure".
- Add `docs/decisions/pipe-writes-queue-and-are-atomic.md` (`status: decided`): the question, this design, the alternative "retry on `Busy` in `usrlib`" (rejected: it polls), the alternative "report the error" (rejected: the output is still lost), the alternative "a fixed queue length" (rejected: the writer beyond it loses output), and the memory cost. `revisit-when`: kernel heap pressure on 486-class hardware.
- Delete the todo file.
- Add `docs/todo/pipe-write-lost-when-kpiped-mailbox-is-full.md` with the mailbox limit from the design (`priority: low`, `date`, `trigger`).

**Step 5: throughput.** Run `bench pipe_path` (see `bench help`) on the tree before M8 and after it, on x86_64 and x86_32, 5 runs each. Record medians, SHAs and the difference in the impl log and the PR body. If a shape is more than twice as slow, stop and ask the maintainer.

Gate: the new case and the unit tests failed before and pass after; `cargo test -p kernel -- --test-threads=1`; `cargo test -p usrlib`; `cargo xtask check`; `ipc_bugs`, `pipes`, `shell_background` and `ctrl_c` pass on both x86 arches. A larger `ipcprobe` can move the riscv64 `rom_release` pin; if V fails there, follow `docs/decisions/ipcprobe-free-pin-repin.md`.

### M9 — the piped-write benchmark has a reader

**Step 1: make the test strict.** In `b3_bench_completes_its_piped_lines` also assert that the report contains `500 2000 13390`. Run it with the old command and record the failure.

**Step 2: fix the command.** Replace `ipcprobe b3-bench | wc -l` with `ipcprobe b3-bench | wc` in the test and in the `b3-bench` usage string. Run the test again: it must pass.

**Step 3: measure again**, after M8, so the numbers describe the merged code. The baseline is the tree before the stdio fix, `5bf6613`, with the probe of `a8ae33c`:

```bash
git worktree add --detach ../b3-base 5bf6613 && cd ../b3-base
git checkout a8ae33c -- apps/ipcprobe tests-integration/tests/ipc_bugs.rs
sed -i 's/b3-bench | wc -l/b3-bench | wc/' tests-integration/tests/ipc_bugs.rs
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

Run `cargo xtask verify` through `xtask-verify` on the final head. Write the verdict lines in the V section of the impl log. Update the PR body: commits table, semantics (the queue and the whole write), verification, benchmarks. Answer the review threads on the todo file and on the benchmark with the commit SHAs. Do not resolve them.
