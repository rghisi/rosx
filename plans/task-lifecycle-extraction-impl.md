# Task lifecycle extraction — implementation evidence log

Parent document: `plans/task-lifecycle-extraction.md`. Base: `main@ded79bd`. Running log of every milestone gate: what was run, what it printed, what it proved. Host: single Linux box, work branch `ccr-8275748e-uumjoq`; toolchain per `rust-toolchain.toml` (pinned nightly + rust-src).

## Decisions taken

- **D6 — rename `reap` to `discard`** (PR review, naming comment after M3). In this code base "reap" already means "consume a completion future's exit report" (`docs/architecture/exit-status-and-ownership.md`: the parent must reap, unreaped reports are forfeited, the shell reaps jobs). The port does the opposite: it spares that future. The rename uses the verb the body itself calls (`discard_waiter`, `discard_owned`, `discard_futures`): `ForReapingTaskResources` → `ForDiscardingTaskResources`, method `reap` → `discard`, `TaskReaper` → `TaskResourceDiscarder`, `LifecyclePorts::reaper` → `discarder`, `Event::Reap` → `Event::Discard`, test `the_reap_clears_connections_futures_and_timer_entries_alike` → `the_discard_clears_connections_futures_and_timer_entries_alike`. Rename only: the body and its internal order did not change.

Deviations from the plan's decisions D1-D5: **none**; each was kept as written.

Plan items that differed from reality:

1. M2 step 5 ("Move `kernel.rs:1020`'s test of the reap body next to the reaper adapter") did not anticipate that `kernel.rs`'s test helpers are module-private; sharing them needed a `pub(crate)` test module, four helper markings and a new `uninstall_stub_kernel`.
2. The V step's `kill_resource_sweep` and `future_ownership` suites exist as no files; their coverage is carried by `ctrl_c`, `boot_and_exit_status` and `shell_single_shots` (the `leaky` witness).

The plan text itself was updated in D6's rename commit so plan and code use the same names.

## Milestones

### M0 — characterisation tests (commit `c95f503`)

Tests that already pinned each teardown step, before any change (all in `kernel/src/kernel.rs`'s test module):

| Step | Kill path | Terminate path |
|---|---|---|
| 1 stamp and notify the completion | `kill_ready_task_stamps_interrupted_and_clears_it_away`, `kill_wakes_a_parent_parked_on_the_completion_future` | `termination_of_the_last_group_member_reclaims_the_groups_futures` (stamp visible, no waiter) |
| 2 mark `Terminated` | `kill_ready_task_stamps_interrupted_and_clears_it_away`, `kill_blocked_task_leaves_it_unresurrectable` | — (state not asserted directly; covered via 4 and 5) |
| 3 reap (`reap_task_resources` body) | `kill_discards_the_owners_other_futures_and_spares_the_completion`, `kill_closes_the_victims_ipc_connections`, `kill_abandons_the_parked_receive_on_the_victims_connection`, `the_reap_clears_connections_futures_and_timer_entries_alike` (body directly) | — |
| 4 `portio::revoke` | `kill_surrenders_the_targets_port_grants` | — |
| 5 group gate (last live member) | `kill_reclaims_the_group_only_when_the_last_member_dies`, `a_loaded_program_group_survives_until_the_last_member_dies_via_kill` | `a_loaded_program_group_survives_until_the_last_member_dies_via_exit` |
| 6 retire asymmetry | the kill tests above leave the scheduler state consistent | `exit_drops_the_task_when_the_scheduler_removes_it` (terminate does not remove; the scheduler does) |

Gaps closed by M0, matching the plan's list:

- `terminate_wakes_a_parked_waiter_with_the_status_and_spares_the_completion` — a watcher parked on the dying task's completion is woken to `Ready`, the completion carries `Clean(7)` and stays consumable, and a sleep future owned by the victim is consumed by the sweep.
- `terminate_surrenders_the_dying_tasks_port_grants` — after `terminate_with_status`, a second task can acquire the dead task's port range; without the revoke, `authorize_acquire` answers `PortRangeBusy` (checked in `platform::portio::acquire`).

Both must pass unchanged before and after M2 — the plan's proof of behavioural neutrality.

Gate: `cargo xtask check > /tmp/opencode/task-lifecycle/m0-check.log 2>&1; echo $?` → `exit=0`, tail: `==> check: all stages green`. `cargo test -p kernel -- --test-threads=1` → 553 passed, 0 failed.

### M1 + M2 — lifecycle, adapters, switch-over (commit `b774494`)

One commit, "Extract the task lifecycle behind narrow ports", as the plan requires: `TaskLifecycle` has no production caller between M1 and M2, and a production item with no non-test caller is banned. (Names in this section predate D6: at this commit the discard step was still called `reap`.)

- Six `For...` ports added to `ports/driven.rs` exactly as the plan specifies; `lifecycle/mod.rs` holds `TaskLifecycle`, `LifecyclePorts`, `KillError` (moved from `kernel.rs`, no re-export kept — `syscall.rs` switched to `crate::lifecycle::KillError`) and the single `teardown`; nine unit tests drive it through one recording fake and touch no global (grep confirms no `services()`, `kernel()`, `kernel_services::init` or `MEMORY_MANAGER` in the file).
- `lifecycle/adapters.rs` holds one struct per port over the leaked `KernelCell` managers (`Box::leak` like `kernel_services::init`) plus `TaskLifecycle::production()`. The reaper body moved verbatim (`discard_waiter` → `close_connections_of` → `discard_owned` → parked/timer prune), and the group-release adapter holds the only `unsafe` (`reclaim_group` then `release_group_allocations`, in that order) with its doc linking `docs/rationale/group-stamped-program-memory.md`, which still describes the group release — no new rationale file needed.
- `Kernel` gained `lifecycle: TaskLifecycle` built with `TaskLifecycle::production()`; `terminate_with_status` keeps the preemption clear and the `current_task` take/restore around `lifecycle.terminate`; `kill_task` keeps the flag scope around the whole `lifecycle.kill` call (checks now run inside the cleared window, which the plan accepts since no check reads the flag) and restores the flag on every path. `Kernel::reap_task_resources` is deleted.
- The reap-body test moved from `kernel.rs` to `lifecycle/adapters.rs`'s test module, driving `TaskReaper` directly with the global services. To share the kill-stage scaffolding, `kernel.rs`'s test module became `pub(crate)`, four helpers were marked `pub(crate)`, and `uninstall_stub_kernel` was added so the moved test can clear `KERNEL_PTR` from outside the module — the one structural detail the plan did not spell out.

`unsafe` baseline: `cargo xtask check-style` reported "unsafe: kernel dropped from 390 to 389" (two blocks deleted in `kernel.rs`, one added in the adapter); `cargo xtask check-style --update-baseline` committed `xtask/style-baseline.txt` with `unsafe kernel 389` in this same commit. No `--allow-increase`.

Gate: `cargo xtask check > /tmp/opencode/task-lifecycle/m1m2-check.log 2>&1; echo $?` → `exit=0`, tail: `==> check: all stages green`. `cargo test -p kernel -- --test-threads=1` → 562 passed (the nine new lifecycle tests, the moved reap test, and every M0 characterisation test unchanged and green).

### M3 — documentation (commit `20ae4a1`)

- `docs/architecture/exit-status-and-ownership.md`: the five statements that named the old owners now name `TaskLifecycle` — the stamp-before-teardown invariant (`TaskLifecycle::terminate`), the sweep invariant (the lifecycle reaper, `ForReapingTaskResources::reap`), the `Exit` divergence (through `Kernel::terminate_with_status` *into* `TaskLifecycle::terminate`), the `Kill` paragraph (`Kernel::kill_task` delegates to `TaskLifecycle::kill`) and the last-live-member gate (`TaskLifecycle::teardown`). The ordering invariants themselves are word for word unchanged.
- `docs/architecture/scheduling-and-interrupts.md`: grep found none of the three names; untouched, as the plan anticipated.
- Final grep `rg 'reap_task_resources|Kernel::kill_task' docs plans AGENTS.md`: no hit outside the historical `plans/*.md` files (not edited) and the `kill_task` mention inside the updated Task-kill sentence, which states the delegation accurately. `reap_task_resources` no longer appears in any doc or in `kernel/`. `terminate_with_status` survives in the docs only as the `Kernel` entry point that delegates.

Gate: `cargo xtask check > /tmp/opencode/task-lifecycle/m3-check.log 2>&1; echo $?` → `exit=0`, tail: `==> check: all stages green`.

### V — merge evidence (first recorded in commit `71bce04`; `cargo xtask verify` green at `20ae4a1`, re-run green at the final head `accff37`)

Quiet-host gate per `AGENTS.md`: before launching, `cat /proc/loadavg` read `0.38 0.24 0.20` against `nproc`=4 and `pgrep -x 'qemu-system-x86'` matched 0 processes; no other suite was live during the run.

Command: `cargo xtask verify > /tmp/opencode/task-lifecycle/verify.log 2>&1; echo $?` → `verify-exit=0`. The log is complete (5,641 lines, ends with the verdict line, no truncation): `==> verify: gate, build, integration on every arch, and boot-test all green`.

Stage list read from the log: check-style, check-arch ("dependency arrows and 486 feature floor hold"), check-isa ("kernel and 43 user ELFs are 486-clean"), build x86_64, integration x86_64, build x86_32, integration x86_32, boot-test ("26 checkpoints, 0 failures, 0 skipped").

Suites per arch: 39 integration suite binaries ran under `integration x86_64` and 39 under `integration x86_32`; `test result: FAILED` appears 0 times in the log. Death-path suites on both arches (each 1 passed, 0 failed — once in each arch section):

| Suite | x86_64 | x86_32 |
|---|---|---|
| `boot_and_exit_status` (terminate, status stamping) | ok 7.04s | ok 7.12s |
| `ctrl_c` (kill of foreground, background spared) | ok 5.54s | ok 5.55s |
| `shell_single_shots` (the `leaky` group-reclaim witness) | ok 3.60s | ok 3.63s |
| `ps_listing` (group accounting after deaths) | ok 2.54s | ok 2.59s |

The plan's `kill_resource_sweep` and `future_ownership` suite names have no files; their coverage is carried by the suites above (noted in "Where reality differed").

`[IRQGUARD]`: the string appears 0 times in the verify log — the interrupt-discipline invariant held, so no stop condition fired. The boot-test line `PASS real-kernel-boot64 — timed out` is the designed pass form: `xtask/src/boot_test.rs` declares `expected: ExitVerdict::TimedOut` for `real-kernel-boot32/64` (the kernel boots to the prompt and stays), gated on the boot console lines and the absence of `!!! PANIC !!!`.

**Review-round verify (final head `accff37`).** After the review commits (`a8a85d2` rename, `5b4f1b7` doc, `accff37` logs + `lib.rs` reorder) the code changed, so verify was re-run. The first rerun **failed** (`exit=101`, log `verify-accff37-flake.log`): `vfs_hdd_flow::register_format_and_carve_directories_on_the_hard_disk_volume` panicked at `tests-integration/src/qemu.rs:263` — "timed out after 60s waiting for output containing `rose>`" with an empty output tail. Diagnosis: the catalogued "zero echo" flake — the `plans/integration-flakiness-assessment-2026-11-20.md` erratum of 2026-11-21 names `register_format_and_carve` in the disk-vanish family that fires only under host load while the same commits go green on CI. The suite had passed both arches on `20ae4a1` 45 minutes earlier; the diff to `accff37` touches no boot/FS/PS/2 path; the same-suite green on the rerun below closes the diagnosis.

Quiet-host gate before the clean rerun: load `0.06`, `pgrep -x 'qemu-system-x86'` empty, `ps aux --sort=-%cpu` showed no burners (the erratum's specific trap). Command: `cargo xtask verify > /tmp/opencode/task-lifecycle/verify-final2.log 2>&1; echo $?` → `verify-exit=0`; the 5,598-line log ends `==> verify: gate, build, integration on every arch, and boot-test all green`; `test result: FAILED` 0 times, `[IRQGUARD]` 0 times, `boot-test: 26 checkpoints, 0 failures, 0 skipped`, `check-isa x86_32: kernel and 43 user ELFs are 486-clean`. Death-path suites, once per arch, all ok: `boot_and_exit_status` 7.55s/7.08s, `ctrl_c` 5.80s/5.55s, `shell_single_shots` 3.55s/3.65s, `ps_listing` 2.54s/2.56s, and `vfs_hdd_flow` itself 12.82s/12.88s — the flaking suite passes on both arches in the clean run.

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

- `M0` | no friction — both characterisation tests and the gate passed on first execution
- `M1+M2` | first module under `lifecycle/`: `mod adapters;` declaration and the `no_std` `alloc::boxed::Box` import each cost one compile-fix cycle, plus one for an `Option<GroupId>` deref in the fakes | TASK | 3 host build cycles (~2 min)
- `M1+M2` | "move the reap test next to the reaper adapter" did not anticipate that `kernel.rs`'s test helpers are private to the module; sharing them needed a `pub(crate)` test module, four helper markings and a new `uninstall_stub_kernel` | PLAN-DEFECT | one small design decision mid-milestone
- `M3` | no friction — doc edits and the gate passed on first execution
- `V` | no friction — `cargo xtask verify` green on the first run, on a host confirmed quiet beforehand
- `Review` | the verb `reap` was chosen for the discard port without noticing it already means "consume the exit report" in the same docs; fixed by the D6 rename | MISSING-FACT | one review round (11 inline comments, fixed in `a8a85d2`, `5b4f1b7`, `evidence-log` commit)
- `Review` | the PR description's Commits table went stale as the evidence commit landed after the body was written | TASK | one description rewrite
- `V-rerun` | `vfs_hdd_flow::register_format_and_carve` hit the catalogued zero-echo flake on the first verify of the final head (`exit=101`), despite the box reading quiet beforehand; green on the clean rerun with the erratum's burner check performed | ENV-TRAP | one failed verify run (~25 min)
