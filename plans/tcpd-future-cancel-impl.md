# Use FutureCancel in the TCP path and the serve loops — implementation evidence log

Parent document: `plans/tcpd-future-cancel.md`. Base: `main@3d67548`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- `plan-status.sh` named M1 as next, but its M0/M3/M4 commit hits (`400b044`, `d8132f7`, `98b7a37`, `5402533`, `9c60777`, `855d6a4`, `e869452`, `6c8f620`) are the stacked PR #231 (tcpd plan) commits matched by step name; the only commit belonging to this plan is `68b52db` (the plan itself) and this log's M0 section was an empty placeholder. The plan states "Nothing in this plan is built yet", so M0 ran first, in plan order, as the skill's "M0 comes first" and "do not start a second milestone before the first has its commit and its impl entry" require.
- M1 supersedes `plans/tcpd-impl.md`'s M6 bullet "close/abort wait for exactly one reply (reusing the pending future when one is outstanding) … The companion Closed {Local} the daemon sends after the Ack may stay in the mailbox": `finish` now releases the outstanding pending future with `FutureCancel` and waits the Close outcome on a fresh future, draining (and releasing) every message queued ahead of the `Ack`. The M6 reuse stays for `read`: `read_timeout`'s timeout path still stashes the pending future and `next_recv_future` still resumes it.
- M1 design review (behaviour change at a protocol edge; the wire itself is untouched): §1 — no new dependency arrow, `usrlib::error::CancelError` rides the existing `tcp-protocol: usrlib` line; §2 — the pending receive future's create paths (`read_timeout`'s stash, `next_recv_future`'s post) and release paths (`next_recv_future` consumes it for a read, `finish` cancels it or, on `AlreadyCompleted`, drains its delivered message once) are listed and checked; §5 — no wire change, every frame stays byte-identical, the stop-and-ask trigger for `protocol/` is an ABI/wire change and this is not one; §7 — the behaviour proof is M3's `tcp_slirp` extension, no measured number moves.
- M1 open choice, settled: the fresh-future loop posts a new `ipc_receive_message` per iteration instead of reusing one future. A consumed future cannot be waited on again, and the codebase's pattern is one parked future per pending message (the daemon loops do the same), so draining the mailbox ahead of the `Ack` requires a fresh post per message.
- M2 settled choice: the timer `retain` drains keep the `retain` shape, with the cancel in the branch that drops the entry — semantically the plan's "explicit drain that cancels every handle whose re-attach failed", in the loop's existing idiom. The cancel result is deliberately ignored on all seven sites per the plan: `AlreadyCompleted` means the future fired and the waitset lost the race, which the loop already survives by sleeping and re-arming.
- M3 deviation, forced by the first run: `run_command` returns when the output predicate matches, not at the prompt. The held-echo command keeps the guest CLI busy for its full 2 s read-timeout silence after printing the echo, so the next command's first keystroke was typed into a busy console and never echoed (`ECHO_ACK_CAP` 500 ms × 3 → panic at `qemu.rs:315`). The test now waits for `rose>` (`expect_output_since` from a fresh mark) after each held-echo command before typing the next. The first-run failure and the fix are in the friction log.

## Milestones

### M0 — pin the behaviour

No production code changed. Edits: three transcript tests in `apps/tcpd/src/server.rs` — `close_with_a_pending_send_completes_pending_with_local`, `a_clean_close_answers_only_the_ack`, `data_that_fires_before_close_leaves_the_ack_as_close_s_only_reply` — next to the existing `close_completes_pending_with_local`, which already pinned the pending-`Recv` transcript.

Gate 1: `cargo test -p tcpd` — **50 passed, 0 failed**. The four Close transcripts pin the exact `Action` sequences `TcpStream::finish`'s drain loop must know (Unverified item 1): a live connection always answers `Ack` first; the companion `Closed { reason: Local }` follows only while the owner held a pending `Connect`/`Send`/`Recv` on that connection (`Server::complete`); once a deferred `Data` has fired for the pending `Recv`, the `Close` answer is `Ack` alone — the client that reuses the pending future (the M6 decision) sees the `Data` as the Close outcome and the `Ack` stays parked. That is the race, now pinned as a transcript.

Gate 2: `cargo xtask check` (suite `check-m0`, `--no-quiet`): **PASS, exit=0, head 68b52db, 121 s**, `DIRTY-TREE` — the dirty tree held exactly the M0 change. Log: `target/suite-logs/check-m0.log`.

Unverified item 2 — settled: `waitset_attach` fails only on `AttachError::{ParentNotFound, ChildInvalid, NestingForbidden, Full}` (`kernel/src/future/waitset_graph.rs::attach`): an absent or stale (generation-mismatched) set or child slot, a duplicate child, a waitset child, or a 17th child (`WAITSET_CHILD_CAPACITY = 16`). The edge maps them to `WaitsetNotFound`, `WaitsetChildInvalid`, `WaitsetNestingForbidden` and `WaitsetFull` (`kernel/src/syscall/futures.rs::attach_error`), mirrored in usrlib. Registry exhaustion fails `waitset_create` instead (`FutureCapacityExhausted`), which takes the sleep-and-continue path and orphans nothing. A healthy loop therefore reaches the attach-failure paths only on misuse: the orphan leak is a bounded corner, and the M2 fix stays per the plan regardless.

Unverified item 3 — settled: `Kernel::cancel_future` answers `CancelError::AlreadyCompleted` when the registry reports the future completed, before any discard path runs (`kernel/src/kernel.rs`), so a delivered message is left for `WaitFuture`. Pinned by #229's kernel tests `cancel_answers_already_completed_and_leaves_a_completed_timer_for_its_caller` (a completed future stays consumable with its report) and `cancel_a_pending_receive_releases_the_parked_entry_and_the_next_message_reaches_a_fresh_receive` (the parked-receive `Ok` path). The host-level usrlib mapping is pinned by `every_error_code_maps_through_every_mirror_totally` (`usrlib/src/error.rs`): `ErrorCode::FutureAlreadyCompleted → CancelError::AlreadyCompleted`. The `finish` drain path's premise holds.

Unverified item 4 — settled by reading `apps/tcp/src` and `tests-integration/tests/tcp_slirp.rs`: the `tcp` CLI discards the close outcome (`let _ = stream.close()`) and its read loop reacts only to `read_timeout`'s answers, and the slirp suite asserts only the echo line, the ping statistics and `tcp refused`. No guest test depends on `finish` consuming a `Data` as the Close outcome; the old `_ => Ok(())` arm is unobserved by any test.

### M1 — `TcpStream::finish` cancels and drains

M0 commit: `47144f9`.

Edit: `protocol/tcp/src/client.rs` — `finish` releases an outstanding pending receive with `Syscall::future_cancel` (`Ok` → released, no message will ever complete it; `AlreadyCompleted` → the delivered message is consumed once through the recv-shaped drain, its `Data` object drained and released, any other outcome discarded; `Consumed` and `NotCancellable` → `Transport`), then waits the Close outcome on fresh futures posted one per iteration, drain-releasing any `Data`/`Eof`/`Failed(other)` queued ahead of the `Ack`; `Ack` and `Failed(BadConnection)` answer `Ok`. The `read_timeout` timeout path keeps stashing the pending future (design item 4); the M6 supersession is recorded under Decisions taken. The existing host tests stay — `finish` is syscall-bound and not host-testable; its proof is M3's guest suite.

Gates: `cargo test -p tcp-protocol` — **12 passed, 0 failed**. `cargo xtask check` (suite `check-m1`, `--no-quiet`): **PASS, exit=0, head 47144f9, 18 s**, `DIRTY-TREE` — the dirty tree held exactly the M1 change, so the verdict judges the M0 head plus the M1 working tree. Log: `target/suite-logs/check-m1.log`.

### M2 — the serve loops cancel their orphans

M1 commit: `b314940`.

Edits: the one pattern at every orphan-drop site in the plan's **Today** — `apps/tcpd/src/main.rs` (the accept attach-failure path, the ipd-message attach-failure path, and the timer `retain` drain), `apps/ipd/src/main.rs` (the same three), `apps/ne2kd/src/main.rs` (the accept attach-failure path and the IRQ-event attach-failure path): `Syscall::future_cancel(handle)` before `X_future = None`, and the cancel in the `retain` branch that drops a failed re-attach. The fired paths (`wait_for_message`/`wait_future` first) stay as they are, and the loops keep retaining their accept futures across iterations — the convention at `network-and-ip.md:9` stands; only orphans get cancelled. No behaviour change on the happy paths, so the guest proof rides M3's suites.

Gate: `cargo xtask check` (suite `check-m2`, `--no-quiet`): **PASS, exit=0, head b314940, 17 s**, `DIRTY-TREE` — the dirty tree held exactly the M2 change, so the verdict judges the M1 head plus the M2 working tree; the gate builds all three daemons for both arch surfaces. Log: `target/suite-logs/check-m2.log`.

### M3 — guest proof

M2 commit: `0649fbc`.

Edit: `tests-integration/tests/tcp_slirp.rs` — after the existing echo exchange, a `hold_echo_server` listener echoes each line and then holds the connection open for 6 s (`HOLD_OPEN`), so the guest CLI's `read_timeout` answers its 2 s timeout with the `Recv` still outstanding and the pending future stashed; the CLI's `close` then rides M1's cancel-and-drain path. A **second** `TcpStream` to the same listener connects, echoes and completes — proving `tcpd` survived the cancelled future and the drained messages. Both new commands wait for `rose>` before the next keystroke (the deviation recorded under Decisions taken). The first-attempt `tcp not configured` retry tolerance is untouched.

Gates, one arch at a time, release kernels rebuilt from this tree (`cargo xtask build <arch>`):

- Suite `m3-int-x86_64` (`tcp_slirp`, `ip_slirp`, `ip_arp_retry`, `--test-threads=1`): first run **FAIL, exit=101** — the prompt-sync defect in the new test's first draft (friction log); after the fix: **PASS, exit=0, head 0649fbc, 52 s**, `DIRTY-TREE` — the dirty tree held exactly the M3 change. `tcp_slirp` itself ran 41.9 s (the old suite ran 36 s; the delta is the two added 2 s silence windows). Log: `target/suite-logs/m3-int-x86_64.log`.
- Suite `m3-int-x86_32` (same three targets): **PASS, exit=0, head 0649fbc, 52 s**, `DIRTY-TREE`. `tcp_slirp` ran 41.5 s. Log: `target/suite-logs/m3-int-x86_32.log`.
- Gate `cargo xtask check` (suite `check-m3`, `--no-quiet`): **PASS, exit=0, head 0649fbc, 16 s**, `DIRTY-TREE`. Log: `target/suite-logs/check-m3.log`.

What this proves on both arches: the timeout → close sequence completes on the new path — the pending `Recv` cancelled, the Close outcome answered `Ack` on a fresh future — and a second connection on the same daemon still works, so `tcpd` survives the cancelled future and the drained messages. It does **not** pin the fix: the sequence passes on the old `finish` too, because no `Data` waits in the mailbox when `close` runs and the CLI discards the close outcome (review finding 2). The race itself is pinned host-side by M0's transcripts (`data_that_fires_before_close_leaves_the_ack_as_close_s_only_reply` and the three Close states) and kernel-side by #229's cancel contract; the guest sequence is the end-to-end regression of the new path, not its discriminator. Not run: `cargo xtask verify` (that is V) and the rest of the integration suites beyond the three named.

### M4 — documentation

M3 commit: `464a4f5`.

Edits: `docs/architecture/network-and-ip.md` — the serve-loop invariant line gains the clause that the three loops (`tcpd`, `ipd`, `ne2kd`) cancel a pending future they orphan on an error path, with the kernel fact ("a pending future dropped *without* cancel still swallows its message") unchanged; the TCP architecture paragraph gains one sentence on the client's timed-out-`Recv` contract (reuse across `read` calls; `close`/`abort` release it with `FutureCancel` and wait the Close outcome on a fresh future, drain-releasing what precedes the `Ack`), and its `tcp_slirp` proofs sentence now names the held-echo timeout → close → second-stream sequence. The tcpd paragraph carried no race sentence and named no retry tolerance, so no supersession note was needed there; the supersession lives in this log's Decisions taken. `docs/todo/serve-loops-can-cancel-instead-of-retaining-accepts.md` stands — it is about cancelling *healthy* accept futures on purpose, still out of scope.

Gate: `cargo xtask check` (suite `check-m4`, `--no-quiet`): **PASS, exit=0, head 464a4f5, 16 s**, `DIRTY-TREE` — the dirty tree held exactly the M4 change. Log: `target/suite-logs/check-m4.log`.

## V — merge evidence

M4 commit: `8538e70`.

Suite `verify` (`cargo xtask verify` — the gate, full integration on both arches and the boot test): **PASS, exit=0, head 8538e70, 461 s**, clean tree — no `DIRTY-TREE`, no `STALE-HEAD`. Log: `target/suite-logs/verify.log`. The verdict belongs to head `8538e70`; the commit that records it here is docs-only.

Review round 1 re-run (review finding 2): suite `verify-review1` (`cargo xtask verify` on the rebased head, which contains `main@63ca205`): **PASS, exit=0, head dc12657, 455 s**, clean tree — this is the verdict that judges the merge result. Log: `target/suite-logs/verify-review1.log`. The commit that records this line is docs-only.

Retro step-end: signals run; no new friction event in V; the milestone friction (M0 resume/plan-status, M3 prompt-sync) is in the friction log above.

## Review rounds

### Round 1 (PR #234 review on `7aa92f2`)

Findings and how each was applied:

1. **Required — the branch did not merge** (`mergeable_state: dirty`): PR #231 squash-landed as `2b7101e`, so the branch still carried its 24 original commits. Applied: rebased the seven plan commits onto `origin/main@63ca205`; the pre-rebase tree at `c2c3c1b` is identical to `2b7101e`, so the rebase applied clean. New SHAs: `f8135e4` (plan), `f00b645` (M0), `6e029ab` (M1), `e0f8a28` (M2), `3d0669e` (M3), `1c43adf` (M4), plus the verdict-recording commit below; the milestone sections above name the pre-rebase SHAs, which are unreachable from the branch after the rebase.
2. **Required — the verify verdict did not judge the merge result**: it ran on `8538e70`, which lacks `main@63ca205`. Applied: `cargo xtask verify` re-runs on the rebased head; the new verdict is appended to the V section above.
3. **Note — the `finish` discard arm** (`Outcome::Eof | Outcome::Failed(_) | _ => {}`): replaced with the explicit variant list `Outcome::Connected(_) | Outcome::Sent(_) | Outcome::Eof | Outcome::Failed(_) => {}`, no wildcard, so a new `Outcome` variant fails the build.
4. **Required — the guest sequence does not pin the fix**: it passes on the old `finish` (no `Data` waits in the mailbox when `close` runs; the CLI discards the close outcome). Applied per the reviewer's second option: the impl log's M3 claim and the PR body no longer say the race is gone from the guest path — the sequence is now described as the end-to-end regression of the new path, and the race is pinned by M0's host transcripts and #229's kernel contract. The `AlreadyCompleted` drain path, which no test reaches, is listed under Not verified in the PR body.

Gate for this round: `cargo test -p tcp-protocol` and `cargo xtask check` on the review-fix code, then `cargo xtask verify` on the final head (V section).

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | plan-status.sh named NEXT: M1 because the stacked PR #231 commits (400b044, d8132f7, 98b7a37 and siblings) matched this plan's M0/M3/M4 step names; verified by hand that no milestone of this plan had run and executed M0 first | PLAN-DEFECT | 1 verification round
M0 | resume.sh refused to check out claude/tcpd-future-cancel: the branch was already checked out in the cosmic-nebula worktree at the same SHA as origin; detached that worktree's HEAD to free the branch | ENV-TRAP | 2 minutes
M3 | the first tcp_slirp run failed: run_command returns on the output predicate, not the prompt, so the second command's first keystroke was typed while the guest CLI sat in its 2 s read-timeout silence and never echoed (ECHO_ACK_CAP 500 ms x 3); fixed by waiting for rose> after each held-echo command | PLAN-DEFECT | one failed suite run
review1 | the M3 impl entry claimed the guest sequence proved the race gone from the guest path, but it passes on the old finish too (no Data waits at close; the CLI discards the outcome) — caught by review; claim corrected, AlreadyCompleted path moved to Not verified | PLAN-DEFECT | one review round
