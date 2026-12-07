# Port authority — implementation evidence log

Parent document: `plans/port-authority.md`. Base: `main@61ce2f9` (branch `plan-port-authority` rebased onto main after PR #211 merged; the plan commit is a clean rebase, no content change). Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux 7.0.0-38-generic, 4 cores, idle at the start of the work (load 0.08). Toolchain: `rustc 1.101.0-nightly (0abfedbc7 2026-10-02)` per `rust-toolchain.toml`.

## Decisions taken

- **D-fallback (M0) — the host stays zero-sized; `Kernel` carries `ports: PortAccess`.** The plan (§B) left the choice open and routed it to M0. Reality: `handle_syscall` (`syscall/mod.rs`) builds every host as a zero-sized value inline at dispatch (`port::handle(&KernelPortHost, &user, request)`), and the merged syscall-edge invariants (`docs/architecture/syscall-edge.md`, PR #208) say `handle_syscall` only routes and that the `hosts.rs` structs hold every call to the `kernel()` global. A host with fields would force `kernel()` into `handle_syscall`. So M1 stores `pub(crate) ports: PortAccess { authority, bus }` on `Kernel` and `KernelPortHost` reads the two references through `kernel()` once per call — the plan's own named fallback.
- **No Send deviation needed (M0).** §A doubted whether `KernelCell<GrantTable>` as a *field* satisfies `Send + Sync` for `ForRevokingPortGrants`. It does: `UnsafeCell<T>` is `Send` (only the auto-`Sync` is blocked) and `KernelCell` carries `unsafe impl<T> Sync for KernelCell<T>` (`kernel/src/kernel_cell.rs`), so the struct is both. Settled by a scratch compile of both shapes (`KernelCell<T>` field and `&'static KernelCell<T>` field) against the same trait bounds: both pass, no error. The plan's struct shape stands; the `kernel_services.rs` leak-the-cell wrapping is not needed inside the authority.

## Milestones

### M0 — pin the behaviour

**1. Every reader of the moving parts** (`rg 'port_io|port_pool|GRANTS|portio::' kernel arch`):

- `arch/x86_32/src/main.rs` + `arch/x86_64/src/main.rs` — set `KConfig.port_io`/`port_pool` only. Unchanged by D6.
- `arch/x86-generic/src/port.rs` — imports `PortIo`, `PortRange`, `PortWidth` (HAL types). Unchanged by D3.
- `kernel/src/kconfig.rs` — the two fields. Unchanged by D6.
- `kernel/src/syscall/hosts.rs` — `KernelPortHost`: the four `authorize_*` free calls, `kernel().port_pool`, and `kernel().port_io` (×4 bus methods). Switches in M1.
- `kernel/src/syscall/port.rs` — imports `PortWidth` only. Unchanged (HAL type stays per D3).
- `kernel/src/lifecycle/adapters.rs` — `PortGrantRevoker` → `portio::revoke`. Deleted in M1 (D5).
- `kernel/src/kernel.rs` — `Kernel.port_io`/`port_pool` fields; test stub (`StubPortIo`, `port_pool: &[]`); the two death-path tests call `authorize_acquire`/`authorize_release` on the global. Switches in M1.
- No other readers: `validate_single`/`validate_block`/`validate_pair`/`validate_span`/`GrantTable`/`Grant`/`covers` have no consumer outside `portio.rs` (`rg 'validate_single|validate_block|validate_pair|validate_span|GrantTable|covers\(' kernel` hits only `portio.rs` and an unrelated test name in `bootinfo.rs`).

**2. How `handle_syscall` builds its hosts** — decision above (D-fallback).

**3. What the 22 `portio.rs` tests pin** (plan §M0.3 list → test): acquire out of pool → `acquire_of_a_range_outside_the_pool_is_rejected` (+ `acquire_straddling_two_pool_entries_is_rejected`); overlap busy → `acquire_overlapping_another_tasks_grant_is_busy` (full span and one contained port); idempotent re-acquire → `acquire_by_the_holder_already_covering_the_range_is_idempotent`; table full → `acquire_beyond_capacity_fails`; release of an unheld range → `release_of_a_partial_or_foreign_span_is_denied` (+ positive hand-back in `release_hands_the_range_to_the_next_holder`); revoke of every entry → `revoke_removes_every_entry_of_the_task`; revoke then reacquire by another task → `revoke_frees_the_range_for_the_next_task`; single and block authorization at range edges → `single_access_straddling_grant_edge_is_denied`, `four_byte_access_fits_exactly_at_grant_end`, `block_access_requires_grant_covering_the_word`, `block_at_grant_end_reaches_beyond_the_grant`; width validation → `width_outside_one_two_four_is_invalid`, `port_plus_width_wrap_or_beyond_is_invalid`, `block_count_bounds_reject_zero_and_overflow`. Extra pins beyond the list: pool admission both ends (`acquire_admits_pool_span_and_authorizes_both_ends`), subrange admission boundary (`acquire_subrange_of_a_pool_entry_is_admitted`), malformed pair (`acquire_pair_malformed_is_invalid`), outsider denial (`ungranted_task_is_denied_every_access`), generation discipline (`recycled_slot_with_new_generation_misses_the_grant`), validation-before-grant order (`malformed_request_is_rejected_before_grant_consultation`). Nothing in the plan's list is missing; M0 adds no test.

**4. The two `kernel.rs` death-path tests** (`kill_surrenders_the_targets_port_grants`, `terminate_surrenders_the_dying_tasks_port_grants`) assert both sides: the victim's acquire succeeds before death, and an heir's identical acquire succeeds after `kill_task`/`terminate_with_status` (which would report `PortRangeBusy` if the revoke never ran).

**Related known hazard, in scope for M2's proof:** `docs/todo/interrupt-dispatch-test-needs-kernel-services-init.md` records that `kill_surrenders_the_targets_port_grants` fails under `--shuffle-seed 5/7` on `main` because the global `GRANTS` leaks state from portio's capacity test. This plan's per-authority state removes that hazard; M2 pins it with the shuffle seeds.

Gate: `cargo xtask check` on the M0 head, captured to `pa-m0-check.log` with the exit code recorded: `exit=0`, `==> check: all stages green`; stages listed: check-style, check-arch, check-isa (43 x86_32 user ELFs 486-clean), tests (64 `test result` lines). Start `2026-12-07T17:43:52+00:00`, end `2026-12-07T17:45:44+00:00`. No code changed in M0 (evidence only), so the existing tests stand as the characterisation set.

### M1 — move the grant policy and switch every user

Moved into `kernel/src/port_authority.rs`: `GrantTable`, `Grant`, `GRANT_CAPACITY`, `PORT_SPACE`, `BLOCK_WORDS_MAX`, `validate_pair`/`validate_single`/`validate_block`/`validate_span` and all 22 tests (rewritten to build `PortAuthority::new(POOL)` per test; `reset_grants()` deleted). Deleted from `platform/portio.rs`: `static GRANTS`, `revoke`, the four free `authorize_*` functions and the whole test module — `portio.rs` now holds only `PortIo`, `PortWidth`, `PortRange` (D3). `PortRange::contains` became `pub(crate)` (judged by the authority's pool check). `PortAccess { authority: &'static PortAuthority, bus: &'static dyn PortIo }` lives with the authority.

Switches: `Kernel::new` leaks one `PortAuthority::new(kconfig.port_pool)` and hands it to `TaskLifecycle::production(port_authority)` and to `Kernel.ports` (replacing `port_io` + `port_pool`); `KernelPortHost` reads `kernel().ports.authority`/`.bus`; `PortGrantRevoker` deleted, `production()` takes the `&'static dyn ForRevokingPortGrants`; `install_stub_kernel` builds a fresh authority over a stub pool (0x620–0x62F, 0x630–0x63F) and the two death-path tests acquire through `kernel().ports.authority` — the same value the lifecycle revokes through. `KConfig` and the arch crates untouched (D6).

Plan deviation recorded: §A said the moved function bodies do not change, and §B said `acquire` no longer takes `pool`. To honour both, the pool-membership check moved out of `GrantTable::acquire` (which now takes no `pool` and stays pool-agnostic) into `PortAuthority::acquire`. The check order is byte-for-byte the observable order of the old function: malformed pair → not-in-pool → holder-idempotent → overlap-busy → insert/capacity. The tests pin the order.

Evidence: `cargo test -p kernel -- --test-threads=1` (after the switch) — exit 0, `test result: ok. 683 passed; 0 failed` (`m1-test.log`, start `2026-12-07T17:55:57+00:00`, end `2026-12-07T17:56:02+00:00`). The suite count is unchanged across the move: the 22 grant tests left `portio` and entered `port_authority`.

Gate: `cargo xtask check` — `exit=0`, `==> check: all stages green`, stages check-style / check-arch / check-isa (43 x86_32 user ELFs 486-clean) / tests (64 `test result` lines, all ok); log 2471 lines, read whole (`pa-m1-check.log`). Start `2026-12-07T17:56:12+00:00`, end `2026-12-07T17:56:29+00:00` — fast because the target was warm from the test run and the unchanged apps. No baseline updates: `check-style` reported no decrease, the `unsafe` count is unchanged, the new file carries no comment.

### M2 — new tests and parallel safety

Added to `port_authority.rs` (section C): `revoke_through_the_revoking_face_frees_the_range_for_another_task` (the `&dyn ForRevokingPortGrants` face, not the inherent path); `two_authorities_with_different_pools_are_independent` (each table answers only its own holders; revoke on one leaves the other's grant live); `a_full_table_still_answers_busy_before_capacity` (the overlap check precedes the capacity check, pinning the moved check order at the table level). Table-full and not-in-pool on a fresh authority are pinned by the moved `acquire_beyond_capacity_fails` and `acquire_of_a_range_outside_the_pool_is_rejected`, which now build their own `PortAuthority::new`. 22 moved + 3 new = 25 module tests.

Parallel order: `cargo test -p kernel port_authority -- --test-threads=4` — exit 0, `test result: ok. 25 passed; 0 failed` (`m2-t4.log`, `2026-12-07T18:01:14+00:00` → `18:01:16+00:00`). No reset helper exists, so order cannot leak.

Shuffled order (the hazard `docs/todo/interrupt-dispatch-test-needs-kernel-services-init.md` recorded against the global `GRANTS`): `cargo test -p kernel -- --test-threads=1 -Z unstable-options --shuffle-seed 5` and `--shuffle-seed 7` — both exit 0, `running 686 tests (shuffle seed: N)`, `test result: ok. 686 passed; 0 failed` (`m2-shuffle-5.log`, `m2-shuffle-7.log`, `18:01:21` → `18:01:23`). The second victim of shared test state in that todo is gone with the global: each authority is per-test or per-stub-kernel. The todo's first victim (the `platform::interrupt` dispatch test needing `kernel_services::init()`) is unrelated to grants and stays open. The whole kernel suite stays `--test-threads=1` (other modules share statics, AGENTS.md).

Gate: `cargo xtask check` — `exit=0`, `==> check: all stages green` (`pa-m2-check.log`, 2474 lines; stage list verified, 64 `test result: ok` lines, no FAILED or error lines). Start `2026-12-07T18:01:35+00:00`, end `2026-12-07T18:01:52+00:00` (warm target).

(`--test-threads=4` result)

### M3 — documentation

`docs/architecture/disk-and-blockd.md`: the port invariant line now ends "…owned by one `PortAuthority` built at boot from the `KConfig` pool and shared by the port syscalls and the task teardown" — the parenthetical invariants (exclusive across tasks, pool-bounded, idempotent for the holder, released on `PortRelease` or at task termination) are word for word unchanged; the design paragraph names `kernel/src/port_authority.rs` and states the one-`&'static`-reference sharing and that `platform/portio.rs` keeps only the HAL types.

`rg 'GRANTS|portio::authorize|platform/portio' docs AGENTS.md` (excluding `plans/`, history): the only hit outside `portio.rs` itself was the `docs/todo/interrupt-dispatch-test-needs-kernel-services-init.md` second-victim paragraph; it is now recorded RESOLVED by PR #212 (cause restated in past tense, evidence pointed at this log's M2 row), with the file's first victim — the dispatch test needing `kernel_services::init()` — left open as that todo's subject. No AGENTS.md line names `GRANTS`, `portio::authorize_*` or `PortGrantRevoker`; the `PortAcquire` line in the blockd invariant is still true verbatim. Re-run of the grep after the edits: no hits.

Gate: `cargo xtask check` — `exit=0`, `==> check: all stages green` (`pa-m3-check.log`; stage list and 64 `test result: ok` lines verified). Start `2026-12-07T18:05:14+00:00`, end `2026-12-07T18:05:28+00:00` (warm target; the records stage checks the doc tree).

### V — merge evidence

Quiet host: `pgrep -x 'qemu-system-x86'` idle, load 0.59 against 4 cores, no other suite live. Head SHA: `753af87a512eb831385e5ed6849333679b88909c`.

`date -Is > verify.start; cargo xtask verify > verify.log 2>&1; echo "exit=$?" >> verify.log; date -Is > verify.end` — start `2026-12-07T18:07:06+00:00`, end `2026-12-07T18:13:36+00:00`, `exit=0`, 5892-line log (files: `/tmp/opencode/verify.{start,end,log}`). Stage list read whole: check-style / check-arch / check-isa (x86_32 kernel + 43 user ELFs 486-clean) / build x86_64 / integration x86_64 / build x86_32 / integration x86_32 / boot-test — `==> boot-test: 26 checkpoints, 0 failures, 0 skipped`, `==> verify: gate, build, integration on every arch, and boot-test all green`. Unit suite inside: 686 passed, 0 failed.

Port-path suites, per arch (quoted from the verify log):

| suite | x86_64 | x86_32 |
|---|---|---|
| `ata_identify` | ok, 1 passed, 1.51s | ok, 1 passed, 1.48s |
| `ata_read` | ok, 1 passed, 1.64s | ok, 1 passed, 1.63s |
| `ata_write` | ok, 1 passed, 1.98s | ok, 1 passed, 1.93s |
| `ata_stress` | ignored by design; separate run below ok, 1.94s | ignored by design; separate run below ok, 1.94s |
| `blockd_refresh_witness` | ok, 1 passed, 2.73s | ok, 1 passed, 2.65s |
| `ne2k_smoke` | ok, 1 passed, 4.95s | ok, 1 passed, 4.86s |
| `ne2k_watch` | ok, 1 passed, 2.23s | ok, 1 passed, 2.20s |
| `fat_partition_flow` | ok, 1 passed, 8.75s | ok, 1 passed, 8.46s |
| `ctrl_c` | ok, 1 passed, 5.66s | ok, 1 passed, 5.50s |

`ata_stress` explicitly, since the suites keep it `#[ignore]`d: `ROSX_KERNEL_ELF=$PWD/target/rosx/release/rosx cargo test -p tests-integration --test ata_stress -- --ignored --test-threads=1` — exit 0, `ata_stress_reads_chunks_and_writebacks_twice ... ok` (`m2-stress64.log`); same with `ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=$PWD/target/rosx-i486/release/rosx-x86_32` — exit 0, ok (`m2-stress32.log`; the first x86_32 attempt panicked naming a wrong ELF path — the x86_32 kernel binary is `rosx-x86_32`, not `rosx` — a launcher mistake, zero cost).

Boot-log comparison before/after (the plan's "if a boot log changes, stop"): `main@61ce2f9` checked out into a scratch worktree, `cargo xtask build` both arches, and head + main booted by-hand through the same scripted QEMU wiring (`boot-capture.sh`, `-debugcon stdio -display none -monitor none -serial none -parallel none`, timeout-killed at 75 s). The full boot transcripts are byte-identical per arch except the pid in QEMU's own `terminating on signal 15 from pid … (timeout)` line (that pid is the capture's own `timeout` process, not guest output): `[INIT] starting rom:atad` → `[ATAD] ATA disk driver` → `[ATAD] ata0 drive0 ready: QEMU HARDDISK sectors=131072` → `[INIT] ATA ready` and every `INIT`/`ATAD`/`BLOCKD`/`KERNEL`/`STAGE` line match exactly on x86_64 and x86_32. No `refused`, no `[IRQGUARD]` in any of the four transcripts, and `IRQGUARD` appears zero times in the verify log.

## Evidence excerpts

PR #212 review item 5: the cited logs live in `/tmp/opencode/` and die with the session, so for each one its start stamp, end stamp, exit line and stage list are copied here (no full logs enter the repository).

`pa-m0-check` — `cargo xtask check` on the M0 head:

```
start: 2026-12-07T17:43:52+00:00
==> check stage: check-style
==> check-style: comments, #[allow], unsafe, 32-bit hazards and records hold
==> check stage: check-arch
==> check-arch: dependency arrows and 486 feature floor hold
==> check stage: check-isa
==> build user-space ELF apps for x86_32
==> build x86_32 kernel
==> check-isa x86_32: kernel and 43 user ELFs are 486-clean
==> check stage: tests
==> build user-space ELF apps for x86_64
==> packed ROM image target/rosx-user/rom.img
==> run unit tests (integration excluded)
==> check: all stages green
exit=0
end: 2026-12-07T17:45:44+00:00
```

`pa-m1-check` — `cargo xtask check` on the M1 head, same stage list, same green:

```
start: 2026-12-07T17:56:12+00:00
==> check: all stages green
exit=0
end: 2026-12-07T17:56:29+00:00
```

`pa-m2-check` — `cargo xtask check` on the M2 head, same stage list, same green:

```
start: 2026-12-07T18:01:35+00:00
==> check: all stages green
exit=0
end: 2026-12-07T18:01:52+00:00
```

`pa-m3-check` — `cargo xtask check` on the M3 head, same stage list, same green:

```
start: 2026-12-07T18:05:14+00:00
==> check: all stages green
exit=0
end: 2026-12-07T18:05:28+00:00
```

`m1-test` — `cargo test -p kernel -- --test-threads=1` after the switch:

```
start: 2026-12-07T17:55:57+00:00
test result: ok. 683 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.18s
exit=0
end: 2026-12-07T17:56:02+00:00
```

`m2-t4` — `cargo test -p kernel port_authority -- --test-threads=4`:

```
start: 2026-12-07T18:01:14+00:00
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 661 filtered out; finished in 0.00s
end: 2026-12-07T18:01:16+00:00
```

`m2-shuffle-5` / `m2-shuffle-7` — full kernel suite, `--test-threads=1 -Z unstable-options --shuffle-seed N`:

```
seed 5: start: 2026-12-07T18:01:21+00:00
running 686 tests (shuffle seed: 5)
test result: ok. 686 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.18s
seed 5 exit=0
end: 2026-12-07T18:01:22+00:00

seed 7: start: 2026-12-07T18:01:22+00:00
running 686 tests (shuffle seed: 7)
test result: ok. 686 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.18s
seed 7 exit=0
end: 2026-12-07T18:01:23+00:00
```

`verify` — `cargo xtask verify` on head `753af87a512eb831385e5ed6849333679b88909c` (the gate stages ran inside and repeat the `pa-m3-check` stage list above):

```
start: 2026-12-07T18:07:06+00:00
==> verify stage: build x86_64
==> verify stage: integration x86_64
==> verify stage: build x86_32
==> verify stage: integration x86_32
==> verify stage: boot-test
==> boot-test: 26 checkpoints, 0 failures, 0 skipped
==> verify: gate, build, integration on every arch, and boot-test all green
exit=0
end: 2026-12-07T18:13:36+00:00
```

`m2-stress64` / `m2-stress32` — `ata_stress --ignored` per arch:

```
x86_64: start: 2026-12-07T18:23:18+00:00
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.94s
exit=0
end: 2026-12-07T18:23:20+00:00

x86_32: start: 2026-12-07T18:23:32+00:00
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.94s
exit=0
end: 2026-12-07T18:23:34+00:00
```

`boot-{before,after}-{x86_64,x86_32}` — headless capture runs, all intentionally timeout-killed at 75 s; the transcripts' content verdict is in the V section above:

```
after-x86_64:  start: 2026-12-07T18:14:23+00:00  end: 2026-12-07T18:15:38+00:00  exit=124 (124=timeout kill, expected)
after-x86_32:  start: 2026-12-07T18:15:41+00:00  end: 2026-12-07T18:16:56+00:00  exit=124 (124=timeout kill, expected)
before-x86_64: start: 2026-12-07T18:20:28+00:00  end: 2026-12-07T18:21:43+00:00  exit=124 (124=timeout kill, expected)
before-x86_32: start: 2026-12-07T18:21:47+00:00  end: 2026-12-07T18:23:02+00:00  exit=124 (124=timeout kill, expected)
```

`rf-kernel-test` — `cargo test -p kernel -- --test-threads=1` on the review-fix head, after the `PortAccess` move (item 3):

```
start: 2026-12-07T19:08:30+00:00
test result: ok. 686 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.18s
exit=0
end: 2026-12-07T19:08:30+00:00
```

## Review round 1 (2026-12-07) — issue comment 7492672685 (head `cb087cb` → `2e0311f`)

The review confirms the switch itself (no `static GRANTS`, no free `authorize_*`, no `PortGrantRevoker`, no comments, no new `unsafe`, plan satisfied) and asks for four fixes plus two optional items. All six are addressed, one commit each; the pre-commit hook ran `cargo xtask check` at every commit, green each time.

| item | fix | commit | gate (hook) |
|---|---|---|---|
| 3 — `PortAccess` in the policy module names the bus | moved to `kernel.rs` beside `Kernel`, `use …portio::PortIo` dropped from `port_authority.rs`, kernel suite re-run: 686 passed | `0e1427a` | green (hook, unstamped; commit 19:05:16Z; the stamped gates on the five later commits all ran on this code) |
| 1 — invariant edited against M3 | line 5 of `disk-and-blockd.md` restored byte-identical to `main` (verified by `diff` against `origin/main`), the `PortAuthority` sentence stays in the Design paragraph | `7230711` | green 19:05:32→19:05:46 |
| 2 — doc claim contradicted `KernelPortHost` | line 13 now reads "reached by the port syscall host through `Kernel.ports` and held by the task lifecycle as its `ForRevokingPortGrants`" (reviewer's suggested text), "cannot drift apart" kept | `3c47e39` | green 19:05:51→19:06:05 |
| 4 — resolved todo kept instead of deleted | the whole "second victim" paragraph deleted per the house rule; the first-victim item stays open | `f2223cd` | green 19:06:12→19:06:25 |
| 6 — duplicate range test (optional) | `docs/todo/grant-table-covers-duplicates-grant-covers.md` added: make `GrantTable::covers` call `Grant::covers`; not fixed in this PR | `a9f980d` | green 19:06:35→19:06:49 |
| 5 — evidence files outside the repository (optional) | "Evidence excerpts" section above carries every cited log's stamps, exit line and stage list | `2e0311f` | green 19:07:55→19:08:09 |

Verify verdict note, corrected in round 2: this paragraph originally claimed the `verify` verdict of the V section stood because "no gate file was touched" after `753af87` — that claim was wrong and is deleted. The house rule (AGENTS.md Toolchain notes, "A suite verdict belongs to the head it ran on") is broader than the round-1 wording: commit `0e1427a` touches `kernel/src/kernel.rs` and `kernel/src/port_authority.rs`, which invalidates the `753af87` verdict on its own. Review round 2 below records the fresh `cargo xtask verify` on the final head.

## Review round 2 (2026-12-07) — issue comment 7494798093 (head `871d041`)

The review confirms all six round-1 items in the code and requires one thing: the `verify` verdict must belong to the final head. Commit `0e1427a` touched `kernel/`, so per the house rule the `753af87` verdict was stale; the round-1 comment's "only if the gate changes" wording was narrower than the rule and is deleted above.

Quiet host confirmed before launch: `pgrep -x 'qemu-system-x86'` found 0 processes, load 0.11 against 4 cores, no live `cargo`/`rustc`.

`cargo xtask verify` on head `871d0410b432076ca52bde10e08f67d0767bbd6c`, stamped run (`date -Is > verify2.start; cargo xtask verify > verify2.log 2>&1; echo "exit=$?" >> verify2.log; date -Is > verify2.end`), 5852-line log read:

```
start: 2026-12-07T20:24:20+00:00
==> verify stage: build x86_64
==> verify stage: integration x86_64
==> verify stage: build x86_32
==> verify stage: integration x86_32
==> verify stage: boot-test
==> boot-test: 26 checkpoints, 0 failures, 0 skipped
==> verify: gate, build, integration on every arch, and boot-test all green
exit=0
end: 2026-12-07T20:29:56+00:00
```

Unit suite inside: 686 passed, 0 failed on each arch. `IRQGUARD` appears zero times in the log. Port-path suites quoted per arch from the same log:

| suite | x86_64 | x86_32 |
|---|---|---|
| `ata_identify` | ok, 1 passed, 1.50s | ok, 1 passed, 1.46s |
| `ata_read` | ok, 1 passed, 1.74s | ok, 1 passed, 1.64s |
| `ata_write` | ok, 1 passed, 1.94s | ok, 1 passed, 1.92s |
| `ata_stress` | ignored by design; separate run below ok, 1.95s | ignored by design; separate run below ok, 1.92s |
| `blockd_refresh_witness` | ok, 1 passed, 2.73s | ok, 1 passed, 2.65s |
| `ne2k_smoke` | ok, 1 passed, 4.98s | ok, 1 passed, 4.84s |
| `ne2k_watch` | ok, 1 passed, 2.23s | ok, 1 passed, 2.23s |
| `fat_partition_flow` | ok, 1 passed, 8.68s | ok, 1 passed, 8.53s |
| `ctrl_c` | ok, 1 passed, 5.67s | ok, 1 passed, 5.52s |

`ata_stress --ignored` explicitly, against the kernels this run built: `ROSX_KERNEL_ELF=$PWD/target/rosx/release/rosx cargo test -p tests-integration --test ata_stress -- --ignored --test-threads=1` and the same with `ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=$PWD/target/rosx-i486/release/rosx-x86_32`:

```
x86_64: test result: ok. 1 passed; 0 failed; finished in 1.95s — exit=0  (verify2-stress64.log)
x86_32: test result: ok. 1 passed; 0 failed; finished in 1.92s — exit=0  (verify2-stress32.log)
```

The boot-transcript comparison (head vs `main@61ce2f9`, byte-identical per arch) was pinned at `753af87` and stands as recorded there; on `871d041` the `[ATAD]` boot path is carried by this run itself — 26 boot-test checkpoints and the `ata_*`/`blockd_*` suites green per arch.

Verdict: `cargo xtask verify` is green on `871d041`. The docs-only commits that follow this record do not invalidate the verdict (only kernel and gate changes do, per the rule), and each keeps its own green pre-commit `cargo xtask check`.

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | session opened detached on an older main; reading `plans/port-authority.md` failed until the PR branch was checked out and rebased | ENV-TRAP | 0
M0 | scratch Send/Sync probe: `rustc --edition 2020` rejected (not a valid edition), retried with 2021 | ENV-TRAP | 0
M1 | ran the edit tool and a `sed -i` on `port_authority.rs` in one parallel tool block; the two writes raced — a deleted helper reappeared and one assert line was truncated to `orCode::PortRangeNotInPool)` — caught by the compiler, fixed with sequential edits | ENV-TRAP | 1 round
V | first x86_32 `ata_stress --ignored` run panicked naming a missing `ROSX_KERNEL_ELF`: passed `target/rosx-i486/release/rosx`, but the x86_32 kernel binary is `rosx-x86_32`; retried with the right path | ENV-TRAP | 0
review (7492672685) | the item-3 commit shipped without the review-item body convention (the pattern lives only in git history; found after the commit), corrected by a message amend with the tree unchanged | MISSING-FACT | 1 round
review (7492672685) | the review-round table first carried estimated gate stamps for the unstamped item-3 hook run; replaced by an explicit unstamped note before the commit | MISSING-FACT | 0
retro (lesson landing) | an inline `pkill -f 'head_branch=plan-port-authority'` to retire a stale CI watcher matched the killing command's own command line and SIGTERMed its own shell; the watcher moved to a script file — the AGENTS.md `-f` self-match rule already covers it | ENV-TRAP | 0
retro (lesson landing) | the docs-only head `3437550` got a GitHub Actions `startup_failure` with zero jobs and `gh run rerun` refused; `ci.yml` is byte-identical to the green `e48b917` head and the commit touched no workflow-read file, so it is a GitHub-side flake — a docs push to re-trigger, never an edit to the identical workflow | ENV-TRAP | 0
review (7494798093) | the round-1 comment's "re-run only if the gate changes" wording was recorded into the impl log and the PR description over the stricter AGENTS.md head rule, which the same review then enforced; round 2 caught it and `verify` re-ran on the final head | MISSING-FACT | 1 review round
