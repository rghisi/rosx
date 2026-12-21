# IPC service classes — implementation evidence log

Parent document: `plans/ipc-service-classes.md`. Base: `main@32f3a7f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The log header said `Base: main@63ca205`; the branch merge-base is `main@32f3a7f` (the plan was written against it, per the plan's own header). Corrected in the M0 commit; `63ca205` is the base of PR #233, not of this branch.
- The plan's Today table says the `boot_plan` `service` probes are "12 hits in `system/src/boot_plan.rs`". That count does not reproduce: `grep -n "\.service(" system/src/boot_plan.rs | wc -l` gives 23, and every one is inside the `#[cfg(test)]` module (it starts at line 249); the shipped plan is built in `arch/x86/x86_64/src/main.rs` and `arch/x86/x86_32/src/main.rs`, each with 7 `.service(...)` probes plus one `.run("rom:attach", &["ATA"])`. The M4 count of "25 name hits" does reproduce: `grep -nE '"(VFS|INPUTD|PS2KEYBOARD|ATA|RANDOM|BULKECHO|PING|BLOCKD|PCI|NE2K)"' system/src/boot_plan.rs | wc -l` gives 25. M4 works from the measured numbers.
- The release-hook test drives `TaskLifecycle::terminate`/`kill` directly with a spy `ForReleasingGroupResources` port that counts and forwards to the real `GroupReleaser`, instead of `kernel().terminate_with_status`: the installed stub kernel carries the production lifecycle, so the direct call is the only unit-level route to the same teardown steps. The kernel-level wiring stays pinned by the `kernel.rs` exit/kill tests.
- The send-to-a-dead-server test drives the real `Kill` path and asserts the server task is `Terminated` before asserting `Ok(())`, so the pin cannot pass on a still-live server.

## Unverified claims, settled by M0

- **What `send` answers after its server is gone:** `Ok(())`. The dead server's mailbox leaks — nothing removes it — so the message queues into a mailbox nobody reads and the client never sees an error. Pinned by `a_send_to_a_dead_server_still_succeeds_into_the_leaked_mailbox`. M1 must therefore add an error path: `unbind_group` removing the mailbox makes `push_back` answer `ConnectionNotFound` on the same connection.
- **`GroupReleaser::release` runs once per group on both death paths:** yes, exactly once on `Exit` and exactly once on `Kill`, through the real adapters. Pinned by `the_group_release_hook_runs_exactly_once_per_group_on_exit_and_kill`.

## Milestones

### M0 — pin the behaviour

Commit: `04268c0` (the six tests, this log's M0 entry, the base-line correction and the friction lines).

Edits (tests only, no production code touched):

- `kernel/src/ipc/ipc_manager.rs`: `bind_connect_succeeds_then_taken_and_absent_names_are_refused` (bind+connect works end to end; a taken name answers `AlreadyBound`; an absent name answers `ServerNotFound`), `names_without_class_instance_syntax_bind_today` (no-slash, multi-slash, empty-segment and empty names all bind — pins the missing validation).
- `kernel/src/lifecycle/adapters.rs`: `the_registry_entry_survives_the_binder_exit_and_a_rebind_is_refused` and `the_registry_entry_survives_the_binder_kill_and_a_rebind_is_refused` (the name outlives the binder on both death paths; the terminated binder leaves no group record), `a_send_to_a_dead_server_still_succeeds_into_the_leaked_mailbox` (settles the first Unverified), `the_group_release_hook_runs_exactly_once_per_group_on_exit_and_kill` (settles the second Unverified; a `GroupReleaseSpy` counts the calls and forwards to the real `GroupReleaser`).

Call-site counts, measured at `3bf9d71` (commands from the repo root):

| What | Command | Measured | Plan table |
|---|---|---|---|
| `Syscall::ipc_bind(` sites | `grep -rn "Syscall::ipc_bind(" --include="*.rs" --exclude-dir=target . \| grep -v "fn ipc_bind" \| wc -l` | 14 | 14 |
| `Syscall::ipc_connect(` sites | same with `ipc_connect` | 23 | 23 |
| `protocol/*` name consts | `grep -rn "SERVICE_NAME" protocol/*/src --include="*.rs" \| grep "pub const"` → 8 consts, plus `SOURCE_NAME_PS2KEYBOARD` at `protocol/input/src/wire.rs:4` | 9 | 9 |
| `KSTATSD_SERVICE_NAME` | `grep -rn "KSTATSD_SERVICE_NAME" --include="*.rs" --exclude-dir=target .` → 1 def (`system/src/kstats.rs:3`), users `kernel/src/kstatsd.rs`, `apps/ps`, `apps/mem` | 1 | 1 |
| `"RANDOM"` literals | `grep -rn '"RANDOM"' --include="*.rs" --exclude-dir=target .` → randomd (bind), ping, shell ×2, threads (+ the boot_plan probe) | 5 | 5 |
| `"PING"` literals | `grep -rn '"PING"' ...` → pong (bind), ping (connect) (+ the boot_plan probe) | 2 | 2 |
| `"BULKECHO"` literals | `grep -rn '"BULKECHO"' ...` → echo (bind), bulk (connect) (+ the boot_plan probe) | 2 | 2 |
| `ATA_SERVICE` | `apps/blockd/src/provider.rs:6` = `"ATA"`, used by `blockd` main/namespace | present | present |
| `attach ATA` args | `grep -n "attach" arch/x86/x86_64/src/main.rs arch/x86/x86_32/src/main.rs` → `x86_64:83`, `x86_32:71` | 2 | 2 |
| `boot_plan` probes | see Decisions taken: 23 `.service(` calls, all in tests; shipped plan in the arch mains; 25 name hits | 23 / 25 | "12 hits" |
| IRQ source names | `system/src/irq.rs` `SOURCE_NAMES` = IRQ0..IRQ15 | 16 | 16 |
| Kernel call sites | `grep -rn "bind_service(" kernel/src \| wc -l` = 18 minus the definition = 17; `grep -rn "\.connect(" kernel/src \| wc -l` = 18; `grep -rn "deliver_to_service(" kernel/src \| wc -l` = 9 minus 2 definitions = 8 | 17 / 18 / 8 | 17 / 18 / 8 |
| Integration markers | `grep -rn "bound IP\|bound TCP" tests-integration/src` → `shared.rs:26` `[IPD] bound IP`, `shared.rs:30` `[TCPD] bound TCP` | 2 | 2 |

Gate:

- `cargo test -p kernel -- --test-threads=1` → `740 passed; 0 failed` (baseline before the edits: 734; the 6 new tests pass on the unchanged production code, which is the point: every pin above is a fact of today's behaviour).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=3bf9d71ca5d5 seconds=124 DIRTY-TREE` (the dirty tree held exactly the M0 test edits; verdict: `target/suite-logs/m0-check.log`). Proves check-style, check-arch, check-isa, the build surfaces and all unit tests stay green with the new tests in place.

No new `unsafe`, no new comments, no lint attribute, no baseline change.

What M1 flips (the tests are changed, not deleted): `names_without_class_instance_syntax_bind_today` becomes a rejection pin; `the_registry_entry_survives_the_binder_exit/kill_and_a_rebind_is_refused` become rebind-succeeds pins; `a_send_to_a_dead_server_still_succeeds_into_the_leaked_mailbox` becomes a `ConnectionNotFound` pin. `bind_connect_succeeds_then_taken_and_absent_names_are_refused` and `the_group_release_hook_runs_exactly_once_per_group_on_exit_and_kill` must stay green through M1.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the impl log header claimed Base main@63ca205; the branch merge-base is main@32f3a7f (63ca205 is PR #233's base) | MISSING-FACT | one git command plus a one-line fix in the M0 commit
M0 | the plan's Today table count '12 boot_plan service probe hits' does not reproduce: measured 23 .service( calls, all inside #[cfg(test)], and 25 binding-name hits (the M4 number) | PLAN-DEFECT | one extra grep round to establish the authoritative counts; recorded in the impl log
