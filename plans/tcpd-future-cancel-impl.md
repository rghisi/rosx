# Use FutureCancel in the TCP path and the serve loops — implementation evidence log

Parent document: `plans/tcpd-future-cancel.md`. Base: `main@3d67548`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- `plan-status.sh` named M1 as next, but its M0/M3/M4 commit hits (`400b044`, `d8132f7`, `98b7a37`, `5402533`, `9c60777`, `855d6a4`, `e869452`, `6c8f620`) are the stacked PR #231 (tcpd plan) commits matched by step name; the only commit belonging to this plan is `68b52db` (the plan itself) and this log's M0 section was an empty placeholder. The plan states "Nothing in this plan is built yet", so M0 ran first, in plan order, as the skill's "M0 comes first" and "do not start a second milestone before the first has its commit and its impl entry" require.

## Milestones

### M0 — pin the behaviour

No production code changed. Edits: three transcript tests in `apps/tcpd/src/server.rs` — `close_with_a_pending_send_completes_pending_with_local`, `a_clean_close_answers_only_the_ack`, `data_that_fires_before_close_leaves_the_ack_as_close_s_only_reply` — next to the existing `close_completes_pending_with_local`, which already pinned the pending-`Recv` transcript.

Gate 1: `cargo test -p tcpd` — **50 passed, 0 failed**. The four Close transcripts pin the exact `Action` sequences `TcpStream::finish`'s drain loop must know (Unverified item 1): a live connection always answers `Ack` first; the companion `Closed { reason: Local }` follows only while the owner held a pending `Connect`/`Send`/`Recv` on that connection (`Server::complete`); once a deferred `Data` has fired for the pending `Recv`, the `Close` answer is `Ack` alone — the client that reuses the pending future (the M6 decision) sees the `Data` as the Close outcome and the `Ack` stays parked. That is the race, now pinned as a transcript.

Gate 2: `cargo xtask check` (suite `check-m0`, `--no-quiet`): **PASS, exit=0, head 68b52db, 121 s**, `DIRTY-TREE` — the dirty tree held exactly the M0 change. Log: `target/suite-logs/check-m0.log`.

Unverified item 2 — settled: `waitset_attach` fails only on `AttachError::{ParentNotFound, ChildInvalid, NestingForbidden, Full}` (`kernel/src/future/waitset_graph.rs::attach`): an absent or stale (generation-mismatched) set or child slot, a duplicate child, a waitset child, or a 17th child (`WAITSET_CHILD_CAPACITY = 16`). The edge maps them to `WaitsetNotFound`, `WaitsetChildInvalid`, `WaitsetNestingForbidden` and `WaitsetFull` (`kernel/src/syscall/futures.rs::attach_error`), mirrored in usrlib. Registry exhaustion fails `waitset_create` instead (`FutureCapacityExhausted`), which takes the sleep-and-continue path and orphans nothing. A healthy loop therefore reaches the attach-failure paths only on misuse: the orphan leak is a bounded corner, and the M2 fix stays per the plan regardless.

Unverified item 3 — settled: `Kernel::cancel_future` answers `CancelError::AlreadyCompleted` when the registry reports the future completed, before any discard path runs (`kernel/src/kernel.rs`), so a delivered message is left for `WaitFuture`. Pinned by #229's kernel tests `cancel_answers_already_completed_and_leaves_a_completed_timer_for_its_caller` (a completed future stays consumable with its report) and `cancel_a_pending_receive_releases_the_parked_entry_and_the_next_message_reaches_a_fresh_receive` (the parked-receive `Ok` path). The host-level usrlib mapping is pinned by `every_error_code_maps_through_every_mirror_totally` (`usrlib/src/error.rs`): `ErrorCode::FutureAlreadyCompleted → CancelError::AlreadyCompleted`. The `finish` drain path's premise holds.

Unverified item 4 — settled by reading `apps/tcp/src` and `tests-integration/tests/tcp_slirp.rs`: the `tcp` CLI discards the close outcome (`let _ = stream.close()`) and its read loop reacts only to `read_timeout`'s answers, and the slirp suite asserts only the echo line, the ping statistics and `tcp refused`. No guest test depends on `finish` consuming a `Data` as the Close outcome; the old `_ => Ok(())` arm is unobserved by any test.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | plan-status.sh named NEXT: M1 because the stacked PR #231 commits (400b044, d8132f7, 98b7a37 and siblings) matched this plan's M0/M3/M4 step names; verified by hand that no milestone of this plan had run and executed M0 first | PLAN-DEFECT | 1 verification round
M0 | resume.sh refused to check out claude/tcpd-future-cancel: the branch was already checked out in the cosmic-nebula worktree at the same SHA as origin; detached that worktree's HEAD to free the branch | ENV-TRAP | 2 minutes
