# IPC service classes — implementation evidence log

Parent document: `plans/ipc-service-classes.md`. Base: `main@32f3a7f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- ABI approval record: this PR changes `system` and `protocol/*` (syscall numbers 46/47, `ErrorCode::IpcInvalidName`, the `ipc_registry` row layout, and every service-name constant's value). The maintainer approved these additions in the session conversation that approved `plans/ipc-service-classes.md` (committed `3bf9d71`, 2026-12-20) — the plan records it at its line 14: "The user approved this ABI addition when approving this plan." No GitHub comment carries the approval; this line is the record.

- The log header said `Base: main@63ca205`; the branch merge-base is `main@32f3a7f` (the plan was written against it, per the plan's own header). Corrected in the M0 commit; `63ca205` is the base of PR #233, not of this branch.
- The plan's Today table says the `boot_plan` `service` probes are "12 hits in `system/src/boot_plan.rs`". That count does not reproduce: `grep -n "\.service(" system/src/boot_plan.rs | wc -l` gives 23, and every one is inside the `#[cfg(test)]` module (it starts at line 249); the shipped plan is built in `arch/x86/x86_64/src/main.rs` and `arch/x86/x86_32/src/main.rs`, each with 7 `.service(...)` probes plus one `.run("rom:attach", &["ATA"])`. The M4 count of "25 name hits" does reproduce: `grep -nE '"(VFS|INPUTD|PS2KEYBOARD|ATA|RANDOM|BULKECHO|PING|BLOCKD|PCI|NE2K)"' system/src/boot_plan.rs | wc -l` gives 25. M4 works from the measured numbers.
- The release-hook test drives `TaskLifecycle::terminate`/`kill` directly with a spy `ForReleasingGroupResources` port that counts and forwards to the real `GroupReleaser`, instead of `kernel().terminate_with_status`: the installed stub kernel carries the production lifecycle, so the direct call is the only unit-level route to the same teardown steps. The kernel-level wiring stays pinned by the `kernel.rs` exit/kill tests.
- The send-to-a-dead-server test drives the real `Kill` path and asserts the server task is `Terminated` before asserting `Ok(())`, so the pin cannot pass on a still-live server.
- M1: the kernel also *delivers* to a name — `arch/x86/*/src/interrupts.rs` calls `deliver_to_service(input_protocol::wire::SOURCE_NAME_PS2KEYBOARD, frame)` — while ps2d binds that name through usrlib, which the `legacy/` shim now prefixes. Left flat, the shim would register `legacy/PS2KEYBOARD` at bind and the kernel would deliver to `PS2KEYBOARD`: the keyboard silent between the shim commit and the milestone that migrates `input`. The const's value change (`"input/ps2keyboard"`, slashed so it bypasses the shim on both sides) was pulled forward into the kernel commit — the exact pattern the plan applies to `irq/irqN` ("the delivery path reads the constant, so it needs no other change"). The plan's ABI note pre-approves every `protocol/*` name-const value change; the later input migration still lands the final name and `bind_instance`.
- M2: the zero class cell answers `IpcInvalidName`, not `IpcServerNotFound`: the class is a filter, not a server, and `ServerNotFound` would misreport it. The code is the existing `0x010D`; the usrlib mirror maps it.
- M2: `connect_class`'s "retries on ServerNotFound" is read as bounded by the listed candidates: it walks the listed paths in order with no re-listing and no invented cap; an empty class answers `ServerNotFound` without connecting. A path that vanished between the listing and the connect falls through to the next candidate, which is the M3 tolerance the plan asks for.
- M2: the row layout holds numbers and layouts only (checklist §5): no policy in `ipc_registry.rs`; the owner/state mapping (`None` → `IPC_OWNER_KERNEL`/`IPC_SERVICE_STATE_KERNEL`) lives in `KernelIpcHost`, the one place that knows the kernel binding semantics. User space carries paths and does not re-validate them (checklist §5: validation happens once, kernel-side).
- M2: `IpcManager::list_services` takes `&TaskManager` instead of a new port: the plan names the join ("through `TaskManager::get_group` under one `IrqCell` section, as `kstatsd` does"), the scan stays free of globals, and both subsystems are kernel-internal siblings wired through `services()`. The one-section join lives in `KernelIpcHost::list_services` (`IPC_LIST_SECTION`).
- M3: the plan says add the app "to the ROM and the boot-disk layout like `ps`" — but `ps` is not in the ROM: `BOOTSTRAP_APPS` (the nine bootstrap daemons) is the ROM, and `ps` ships through the boot disk (`APP_DIRECTORIES` + the xtask `USER_APPS` table + the arch rule). `ipc` follows `ps`'s real route: boot disk only; the ROM stays bootstrap-only.
- M3: the default harness session carries no NIC, and `ne2kd` attaches the NIC before it binds any service name — without hardware it exits unbound, so neither `legacy/NE2K` nor the `irq` class exists at boot. The shared-session cases pin what the boot plan really binds there (`legacy` VFS/BLOCKD/INPUTD/PCI — `pcid` binds unconditionally after winning its config ports — the kernel-hosted `kstats/kstatsd0`, and `input` via ps2d); the `ipd -> ne2kd` tree case gets its own `spawn_ne2k_isa` session, the pattern every existing `start_ipd` test uses.
- M3: `content_since` captures the stream up to the point the marker is found, so integration assertions target lines that precede the marker: the help case waits for `examples:` and asserts the usage lines above it.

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

### M1 — owner, syntax, unbind, `bind_instance`

Commits, each leaving the tree green; the wire-change rule splits `system` from the kernel:

- `d25a11a` — the `system` wire step: `ErrorCode::IpcInvalidName = 0x010D` (additive; `from_code` arm; the totality test array 38 → 39), `KSTATSD_SERVICE_NAME = "kstats/kstatsd0"`, `irq::SOURCE_NAMES = "irq/irq0" ..= "irq/irq15"`. Both the bind side and the client side read these constants, so every runtime path stays consistent at this head; no behaviour changes yet.
- `547a0a7` — the usrlib step: `Syscall::ipc_bind`/`ipc_connect` prefix a slashless name with `legacy/` (`legacy_name`, unit-tested); `IpcBindingError::InvalidName` mapped from the new code (the mirror test walks 35 codes); `bind_instance(class, stem, bind)` generic over the bind fn with `INSTANCE_NUMBER_CAP = 16` per `docs/decisions/ipc-instance-number-cap.md`, pinned by five fake-binder tests: distinct instances, number reuse, the cap, the early error return, and no class whitelist.
- `27427b6` — the kernel step: `IpcServerBinding.owner: Option<GroupId>`; `bind_service(service, owner)` validates `class/instance` syntax (exactly one `/`, both segments non-empty, ASCII alphanumerics plus `-`/`_`, at most 32 bytes) and answers `IpcInvalidName`; `connect` of an invalid name answers `ServerNotFound` naturally. `IpcManager::unbind_group(group)` removes the group's registry entries, bindings and mailboxes (parked accepts are abandoned through the existing `mailbox_manager.remove`); the new `ForReleasingGroupServices` port runs it from `GroupReleaser::release`; `hosts.rs` passes `caller_group()`, kstatsd and the kernel-hosted binds pass `None`. All kernel test `bind_service`/`connect` names move to class/instance syntax. `protocol/input`'s `SOURCE_NAME_PS2KEYBOARD` becomes `"input/ps2keyboard"` (see Decisions taken).

Tests flipped (changed, not deleted): `names_without_class_instance_syntax_bind_today` → `names_without_class_instance_syntax_are_refused` (adds the charset pin and the 32/33-byte boundary); `the_registry_entry_survives_the_binder_exit/kill_and_a_rebind_is_refused` → `the_binder_exit/kill_releases_its_name_and_a_restart_rebinds`; `a_send_to_a_dead_server_still_succeeds_into_the_leaked_mailbox` → `a_send_to_a_dead_server_answers_the_error_path` (`ConnectionNotFound` — the error path M0 said must be added, delivered by the mailbox removal, not by a new code path).

Tests added: `a_thread_exiting_before_its_siblings_keeps_the_groups_name` (adapters.rs; a `new_entrypoint_task` sibling joins the leader's group, the thread's Exit keeps the name, the leader's Exit releases it); `unbind_group_releases_only_the_groups_names`; `unbind_group_removes_the_mailbox_and_keeps_the_clients_connection` (the parked accept is abandoned, the client connection survives and stays parkable, an accept on the removed binding answers the error future); `unbind_group_scans_a_thousand_entry_registry`. The two M0 pins that must stay green did.

Gate:

- `cargo test -p kernel -- --test-threads=1` → `744 passed; 0 failed` (740 at M0 plus the 4 new tests).
- `cargo test -p system` → `129 passed; 0 failed`.
- `cargo test -p usrlib` → `66 passed; 0 failed` and `3 passed; 0 failed`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → `PASS m1-check exit=0 head=547a0a7a90aa seconds=42 DIRTY-TREE` (verdict: `target/suite-logs/m1-check.log`).
- `bash .claude/skills/xtask-verify/scripts/suite.sh m1-smoke-x86_64 cargo xtask test` → `FAIL m1-smoke-x86_64 exit=101 head=27427b614fdc seconds=262 DIRTY-TREE`: every unit suite green (kernel 744), one integration test failed — `partitioned_hdd_flow::slices_are_first_class_devices_on_a_partitioned_disk` timed out after 60 s waiting for the `rose>` prompt with empty captured output, the zero-echo pattern the flakiness assessment lists as Med (row 35). The single-target rerun: `PASS m1-smoke-x86_64-rerun-partitioned_hdd_flow-x86_64 exit=0 head=27427b614fdc seconds=10`. Per the xtask-verify rule only a second failure is real; there was none.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m1-smoke-x86_32 cargo xtask test` → `PASS m1-smoke-x86_32 exit=0 head=27427b614fdc seconds=254 DIRTY-TREE` (verdict: `target/suite-logs/m1-smoke-x86_32.log`; 115 `test result: ok` lines, zero failures, kernel unit suite 744). The `legacy/` shim kept every daemon working on both arches: boot reached the shell and the integration suites that exercise ipd, tcpd, vfsd, blockd, ps/mem/kstatsd and the demo services all passed.

No new `unsafe`, no new comments, no lint attribute, no baseline change (check-style green on all three commits).

### M2 — list syscalls

Commits, each leaving the tree green; the wire/layout commit stands alone and is revertible (checklist §5):

- `a7686d5` — the `system` wire step: `system/src/ipc_registry.rs` — a version byte plus `u32` entry count header (5 bytes), fixed strides (class: 32 bytes; service: 295 bytes — 32-byte NUL-padded path, owner `u32`, state `u8`, link count `u8`, overflow `u8`, 8 × 32-byte link paths), `encode_class_list`/`encode_service_list` write whole entries into the caller buffer and answer the size needed, `decode_list_header`/`decode_class`/`decode_service_entry` read them back. Nine round-trip tests: both round-trips, the full-32-byte path without a terminator, the 8-link cap with the overflow flag, the short buffer writing whole entries and answering the needed size, the sub-header buffer writing nothing, the empty list, a foreign version refused, and NUL padding.
- `e91fb46` — syscall numbers 46 and 47 with the kernel routing in one commit: the dispatcher's `domain()` match is exhaustive, so a variant without its routing arm fails the build; the number and the route cannot be split. The edge stays pure: `decode` arms answer requests, `handle` writes the listing through `UserMemory::write_bytes_mut`, and `ListServices` takes the boxed class cell first — a zero cell answers `IpcInvalidName` without reaching the host. `IpcManager` gains the pure scans `list_classes()` (sorted distinct first segments of the sorted registry keys) and `list_services(&TaskManager, class)` (one row per key: path, owner, and the links — the owner group's client connections, joined through `TaskManager::get_group`, each connection's server mailbox resolved against the registry; a vanished target drops the link but keeps the client connection). `KernelIpcHost` runs the join under one `IrqCell` section, as the kstatsd process table does.
- `9044a8a` — the usrlib step: the raw wrappers `Syscall::ipc_list_classes`/`ipc_list_services` (buffer in, needed size out); the policy `ipc_list_classes`/`ipc_list_services` retry on a short buffer until the listing fits, then decode through the shared layout — a listing that does not decode is `Malformed`, never a partial view; `connect_class(class, list, connect)` walks the listed candidates retrying on `ServerNotFound`, answers `ServerNotFound` on an empty class without connecting, and returns any other error at once; `IpcRegistryError`/`ConnectClassError` with the mirror totality test extended.

Tests added: the 9 `system` tests above; 5 kernel scan tests (`list_classes_derives_the_sorted_distinct_first_segments`, `a_class_vanishes_with_its_last_service`, `links_resolve_through_the_clients_group`, `a_link_to_a_vanished_path_is_skipped`, `kernel_hosted_rows_carry_no_links`); 4 kernel edge tests (`the_listing_numbers_decode_to_their_requests_without_answering`, `list_classes_answers_the_needed_size_and_writes_what_fits`, `list_services_takes_the_class_cell_and_writes_the_buffer`, `a_zero_class_cell_is_refused_before_the_host_and_the_buffer`); 8 usrlib tests (the two retry walks, the refused listing, the malformed blob, and four `connect_class` rules).

Gate:

- `cargo test -p system` → `138 passed; 0 failed` (129 plus the 9).
- `cargo test -p kernel -- --test-threads=1` → `753 passed; 0 failed` (744 plus the 9).
- `cargo test -p usrlib` → `74 passed; 0 failed` and `3 passed; 0 failed` (66 plus the 8).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-wire-check cargo xtask check` → `PASS m2-wire-check exit=0 head=e6dd9cdf1bae seconds=51 DIRTY-TREE` (verdict: `target/suite-logs/m2-wire-check.log`).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-syscalls-check cargo xtask check` → `PASS m2-syscalls-check exit=0 head=a7686d5eea74 seconds=44 DIRTY-TREE` (verdict: `target/suite-logs/m2-syscalls-check.log`).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-policy-check cargo xtask check` → `PASS m2-policy-check exit=0 head=e91fb461f5d0 seconds=36 DIRTY-TREE` (verdict: `target/suite-logs/m2-policy-check.log`).

No new `unsafe`, no new comments, no lint attribute, no baseline change (check-style green on all three commits). The milestone gate needs no integration smoke: the new syscalls have no user until the `ipc` app.

### M3 — the `ipc` app

Commit (one; the app, its shipping and its tests are one unit):

- `5a75025` — `apps/ipc`: `classes`, `ls [class]` and `tree` render the registry the listing syscalls answer; `help` (and `help <subcommand>`) is answered before any listing, and a bare call prints the usage and exits 0. `tree` prints the kernel-resolved links, so a link to a vanished path simply does not appear — the kernel scan already drops it. The app ships the `ps` route: a `APP_DIRECTORIES` entry (`bin`), the xtask `USER_APPS` table, the `ipc: system usrlib` dependency rule. Two integration tests: `ipc_listing_cases_share_one_session` (four shared cases — the boot classes, `legacy` services plus the kernel-hosted `kstats/kstatsd0` row, an absent class, help) and `ipc_tree_shows_ipd_linked_to_ne2kd` on a dedicated `spawn_ne2k_isa` session.

Tests added: no unit tests beyond the `boot_disk` table test widened to 46 apps with `ipc` in `bin`; the 2 integration tests above (4 shared cases + 1 ne2k case).

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-app-check cargo xtask check` → `PASS m3-app-check exit=0 head=577790400c5a seconds=19 DIRTY-TREE` (verdict: `target/suite-logs/m3-app-check.log`; the pre-commit hook re-ran the gate at commit time).
- `bash .claude/skills/xtask-verify/scripts/suite.sh m3-ipc-x86_64 cargo test -p tests-integration -- ipc_listing ipc_tree_shows --test-threads=1` → `PASS ... exit=0 head=577790400c5a seconds=7` — both tests ok (verdict: `target/suite-logs/m3-ipc-x86_64.log`).
- The same targeted run under `ROSX_ARCH=x86_32` → `PASS m3-ipc-x86_32 exit=0 head=577790400c5a seconds=7` — both tests ok (verdict: `target/suite-logs/m3-ipc-x86_32.log`).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-full-x86_64 cargo xtask test` → `PASS m3-full-x86_64 exit=0 head=5a7502581b74 seconds=270` (verdict: `target/suite-logs/m3-full-x86_64.log`; 116 `test result: ok` lines, zero failures, both new tests inside).
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-full-x86_32 cargo xtask test` → `PASS m3-full-x86_32 exit=0 head=5a7502581b74 seconds=274` (verdict: `target/suite-logs/m3-full-x86_32.log`).

No new `unsafe`, no new comments, no lint attribute, no baseline change (check-style green on the commit).

### M4 — per-protocol migration

One commit per protocol, each leaving the gate green; the `ATA_SERVICE` value change rides the ata commit, not the block one, because moving it earlier would break blockd→atad dialing before atad binds the new name:

- `bf8e24b` — block: blockd binds `block/blockd0` with `bind_instance`; the block client's `Block::connect` takes the class; `init`'s `await_service` grows a `probe_connect` that tries `ipc_connect_class` first and falls back to the raw connect so unmigrated flat probes still resolve through the `legacy/` shim (transitional — removed with the alias in M5). The attach key stays `"ATA"`: it is a register key, not an IPC name.
- `63bbe94` — ata: `ATA_SERVICE` becomes `"ata"` (register key, attach argument and arch mains follow); `Block::connect`'s parameter renames `service`→`class`; the disk-boot test's attach marker and the six test files' attach arguments follow. `protocol/block`'s wire sample data (`"ATA"` strings) stays — arbitrary encode fixtures, not name contracts.
- `0cddb70` — pci: pcid binds `pci/pcid0`; the pci client follows the class; the boot probe, the listing class list and `ipc ls pci` follow; the built-disk boot test waits for `[INIT] pci ready`. The first x86_32 run failed on a stale `[INIT] PCI ready` marker (x86_32-only test); fixed, rerun green.
- `b0eec1c` — ethernet: ne2kd binds `ethernet/ne2k0`; the shared net client moves ipd, ne2k and arp at once; the boot probe, the `[INIT] ethernet service exited before ready` marker and the tree's `-> ethernet/ne2k0` link follow. The irq event-source bind stays on the kernel-delivered `irq/irqN` names.
- `500b51b` — ip: ipd binds `ip/ip0`; the shared ip client moves ipd's two consumers (the ip app, tcpd) at once; the `start_ipd` ready marker follows the printed constant (`[IPD] bound ip`); the tree case names `ip/ip0`.
- `2c77c2f` — tcp: tcpd binds `tcp/tcp0`; the tcp client follows; the daemon's static `bound TCP` banner keeps the harness marker unchanged.
- `bd82865` — vfs: vfsd binds `vfs/vfsd0`; the vfs client that every file tool, init, the shell and mount share follows the class; the boot-plan fixtures move to the `vfs` probe and the legacy class shrinks to inputd.
- `6bb5707` — input: inputd binds `input/inputd0`. The keyboard source is kernel-delivered, so ps2d keeps binding `SOURCE_NAME_PS2KEYBOARD` verbatim — instance allocation cannot apply to a kernel-delivered name. The input class holds both, so the consumers that want the multiplexer specifically take the explicit instance path: ps2d and usrlib's input layer dial `SERVICE_NAME_INPUTD` (a new const beside the other names) instead of a class connect, which could land on ps2d's own delivery endpoint when inputd is down and silently kill the keyboard. The first x86_64 run failed on a never-echoed keystroke: usrlib's input layer still dialed the flat name through the shim — fixed in the same round. The legacy class empties: the listing test pins `no services in class: legacy` for a class whose last service moved, and every boot service names its class.
- `fd831c7` — demo names: randomd binds `random/random0`, pong `ping/pong0`, echo `bulk/echo0`; the ping, bulk, threads and shell clients and the boot-plan roster probe follow. kstats and irq needed no change: `KSTATSD_SERVICE_NAME` became `kstats/kstatsd0` in M1 and the irq event sources bind `SOURCE_NAMES` verbatim because the kernel delivers to the exact path; a sweep confirmed no stale literals.
- `4a9af29` — the ctrl-c fix the full-suite run caught: the shell launcher's control watcher dialed the bare `input` class name, which the legacy shim still rewrites to `legacy/input`; the watch failed open-silently, the foreground app never saw the interrupt key and `ctrl_c_kills_the_running_foreground_app` timed out on the missing `^C` echo — twice, so real, not the flake. The watcher takes `SERVICE_NAME_INPUTD` like the other multiplexer consumers.

Tests: no new unit tests; existing boot/listing/demo tests updated per protocol, and the listing test restructured twice (legacy shrinks at vfs, empties at input).

Gates (verdicts in `target/suite-logs/`, head shown is the tree the gate ran on):

- check-style green per commit via the pre-commit hook; explicit runs `m4-block-check`, `m4-ata-check`, `m4-pci-check`, `m4-eth-check`, `m4-ip-check`, `m4-tcp-check`, `m4-vfs-check`, `m4-input-check`, `m4-demo-check`, `m4-ctrlc-check` — all `PASS`.
- Per-protocol integration runs on both arches, each `PASS`: `m4-ata-x86_64` (37 s) + `m4-ata-apps-x86_64`, `m4-ata-x86_32` (42 s); `m4-pci-x86_64` (18 s), `m4-pci-x86_32` (20 s after the marker fix); `m4-eth-*` (44 s/42 s); `m4-ip-*` (65 s/62 s, the full ipd→ne2kd→slirp chain); `m4-tcp-*` (55 s/54 s); `m4-vfs-*` (54 s/53 s, the disk and register flows); `m4-input-*` (39 s/41 s); `m4-demo-*` (19 s/16 s). The first `m4-pci-x86_32` and `m4-input-x86_64` runs failed on stale markers and the shimmed usrlib dial respectively; both were cause-fixed and rerun green.

No new `unsafe`, no new comments, no lint attribute, no baseline change (check-style green on every commit).

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-full-x86_64 cargo xtask test` → `PASS m4-full-x86_64 exit=0 head=4a9af298706c seconds=270` (verdict: `target/suite-logs/m4-full-x86_64.log`; 116 `test result: ok` lines, zero failures). The first run of this suite at `fd831c7` failed on `ctrl_c_cases_share_one_session`; the single-target rerun failed identically, so it was real — the launcher fix above is what turned it green.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-full-x86_32 cargo xtask test` → `PASS m4-full-x86_32 exit=0 head=4a9af298706c seconds=270` (verdict: `target/suite-logs/m4-full-x86_32.log`; 116 `test result: ok` lines, zero failures).

### M5 — remove the aliases, update the docs

- `9ea77bd` — the `legacy/` prefixing leaves `usrlib`'s connect and bind wrappers together with its unit test, and `init`'s transitional `probe_connect` fallback collapses to a direct `ipc_connect_class` probe. No todo entry was deleted: the plan's named todos (`ipc-describe-command`, `ipc-sys-projection-and-kipcd`, `iprouterd-and-multi-nic`) are its out-of-scope list, not completions — the "if any" is none.
- Docs: `network-and-ip.md` names the `ethernet/ne2k0`, `ip/ip0` and `tcp/tcp0` classes where it named flat bindings; `boot-plan.md` carries the shipped plan's real probe strings (`attach ata`, `pci`, `ethernet`) and the class-discovery probe; `disk-and-blockd.md` names the `ata` class; `ipc-and-futures.md` and `syscall-edge.md` gain the service-class and listing-syscall (46/47) sentences; the service-provisioning decision records that a future service manager composes on `IpcListClasses`/`IpcListServices`, `ipc_connect_class` and `bind_instance`.

Gate:

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m5-check cargo xtask check` → `PASS m5-check exit=0 head=bf56a06ab2bd seconds=33 DIRTY-TREE` (verdict: `target/suite-logs/m5-check.log`).
- `grep -rn '"legacy/' .` finds nothing outside this plan and the decision records.
- Shim-out regression on both arches (the removal touches every dial): `PASS m5-smoke-x86_64` (91 s) and `PASS m5-smoke-x86_32` (89 s) over `ctrl_c_cases`, `boot_shell_and_exit_status`, `ipc_listing_cases`, `shell_random_capability`, `ipc_tree_shows` (verdicts: `target/suite-logs/m5-smoke-*.log`).

No new `unsafe`, no new comments, no lint attribute, no baseline change (check-style green on the commit).

## V — merge evidence

- `bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify` → `PASS verify exit=0 head=a034ce6dbd6d seconds=1503` (verdict: `target/suite-logs/verify.log`; gate, build, integration on both arches and the boot-test all green).
- The first verify at `f3b92c7` failed on `shell_single_shots`: the waitset app's dynamically built slashless scratch names (`WAITSET` via `format!`) passed every literal sweep because they were never literals — the kernel's class/instance validation refused the bind once the shim stopped rewriting it. Fixed in `a034ce6` (the four prefixes become `waitset` class paths); the failing target was rerun once first, then the full verify passed as above.

### Merge with origin/main — `d85503d`

main brought #239 (the boot plan moves from the `BootPlan` builder to arch-owned `init.cfg` files), the riscv64 port with `uartd` and the mmio syscalls, and a wider app roster. The merge reconciles both sides:

- **Syscall renumbering.** main's `MmioAcquire`/`MmioRelease` took 46/47; the listing syscalls move to `IpcListClasses` 48 and `IpcListServices` 49. The docs (`syscall-edge`, `ipc-and-futures`, the service-provisioning decision) and the PR body follow; the code carries the numbers only in the enum, so nothing else moves.
- **The configs carry the classes.** Both x86 `init.cfg` files probe `ata`, `block`, `vfs`, `input`, `input/ps2keyboard0`, `pci`, `ethernet` with `run rom:attach ata`; the riscv config probes `vfs`, `input`, `uart/uartd0`. `system::boot_plan` is gone (main deleted it; this branch's fixture edits died with it) — the grammar lives in `apps/init/src/plan.rs` and its fixtures are name-agnostic.
- **`uartd` joins the input migration.** `SOURCE_NAME_UART` becomes `uart/uartd0` (the kernel validates every bind now), its help names the service, and its inputd connection takes the explicit `SERVICE_NAME_INPUTD` path like ps2d's.
- **The probe defect the merge exposed.** With the `legacy/` shim gone, `await_service` resolved every probe through class discovery — which lists classes, not instance paths. ps2d's keyboard source and uartd's uart source could never answer, so every boot burned the full 10 s probe budget and printed `not ready`; no assertion pinned the answer line, so both-arches verify stayed green. `probe_ready` now connects slashed probes directly and discovers class probes. The guard that would have caught it lands with this merge: `kernel_boots` asserts all six x86 probe answer lines, instance path and classes both.
- **The app tables merge.** `USER_APPS`/`APP_DIRECTORIES` reach the 48-app union (`ipc` plus main's `uartd` and `mmio`); `ALL_ERROR_CODES` reaches 44; the arch-crate dependencies stay at `input-protocol` (the interrupt delivery reads the constant).
- **The listing tests meet riscv.** verify runs every registered arch, and riscv had never seen these tests: its ROM roster (`RISCV64_APPS`, main's list) lacked `ipc`, and the assertions pinned the x86 device chain. `ipc` joins the riscv roster; the class assertions split on `disk_root()` (riscv carries `input`/`kstats`/`vfs`/`uart`, not `block`/`pci`/ps2d); the ne2k tree test takes the standard `requires_ne2k` skip. Two markers waited on lines the stream had not flushed yet — the markers now name the last asserted column.
- **The riscv free floor re-pins.** `rom_release`'s riscv free-floor (255650, main's #232 pin) predates this branch's kernel growth and the larger ROM. Re-measured at `208b6e1` on two consecutive boots: 255387 KiB both times; the floor follows the `be6ddff` convention at measured minus 8 KiB — 255379.

### Second merge with origin/main — `8601d52`

main's #237 landed after the first merge: the all-apps help sweep runs on riscv64 and uartd's summary took the driver-daemon phrasing. The merge keeps both sides: uartd's summary reads `source uart/uartd0; client: inputd` (the new phrasing with the class name), `ipc` joins the riscv roster in its new home (`system::boot_disk::RISCV64_APPS`, 33 apps — main moved it out of `xtask`), init's imports union (`Command` for the help sweep, `ipc_connect_class` for the probes), and the boot-plan grammar paragraph keeps the class probes alongside main's new `init help` sentence. main's riscv help sweep panics on a roster app without a directory-table entry; `ipc` carries `Directory::Bin`, so the union is sound.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the impl log header claimed Base main@63ca205; the branch merge-base is main@32f3a7f (63ca205 is PR #233's base) | MISSING-FACT | one git command plus a one-line fix in the M0 commit
M0 | the plan's Today table count '12 boot_plan service probe hits' does not reproduce: measured 23 .service( calls, all inside #[cfg(test)], and 25 binding-name hits (the M4 number) | PLAN-DEFECT | one extra grep round to establish the authoritative counts; recorded in the impl log
M0 | plan-status.sh attributed the M0 commit to M1 because the commit body mentions the token 'M1'; NEXT jumped to M2 while M1 was untouched | ENV-TRAP | one read of plan-table.sh plus a manual correction; future commits avoid naming other steps by bare token
M1 | the plan's milestone scope missed the kernel-to-ps2d delivery boundary: SOURCE_NAME_PS2KEYBOARD stays flat until the input migration while the legacy/ shim prefixes ps2d's bind, which would silence the keyboard in between | PLAN-DEFECT | one grep of the deliver_to_service call sites plus pulling the const value change forward in the kernel commit
M1 | partitioned_hdd_flow zero-echo timeout on the first boot after a kernel rebuild (the flakiness assessment's Med row 35); single-target rerun PASS in 10 s | ENV-TRAP | 1 rerun round, anticipated by the xtask-verify rerun procedure
M2 | the pre-commit final-newline rule caught the new system/src/ipc_registry.rs (written without its trailing newline); fixed with printf and re-committed | ENV-TRAP | 1 re-commit round
M3 | the first integration draft expected the `irq` class and `legacy/NE2K` on the default session; the harness default carries no NIC and ne2kd exits before binding, so neither exists at boot — restructured around what the boot plan really binds, with the tree case on its own ne2k session | PLAN-DEFECT | 1 failed round (the `irq` assertion), then the restructure
M3 | `expect_output_since` captures the stream up to the marker, so the help case asserted lines after the marker and saw a truncated capture; the marker moved to `examples:` | ENV-TRAP | 1 failed round
M4 | the grep -rn ... | head sweep for stale markers hid the remaining hits twice: the ata attach markers in four test files and the x86_32-only '[INIT] PCI ready' marker survived the first sweep and failed a gate round each | ENV-TRAP | two failed gate rounds, each cause-fixed
M4 | cargo test stops at the first failing integration binary, so a run reports one failure while later binaries may hold more; the libtest filter also matches test fn names, not file names | ENV-TRAP | one extra per-file test-fn grep per gate round
M4 | the plan's call-site map missed two shim-dialling input clients - usrlib's input layer and the shell launcher's control watcher - which both rewrote through legacy/ after inputd moved; the keystroke and ctrl-c suites caught them | PLAN-DEFECT | one failed integration round plus one full-suite round, both cause-fixed
V | the legacy shim masked the kernel's class/instance name validation from dynamically built slashless names: the waitset app's format!-built WAITSET scratch names never appeared in any literal sweep, and only the post-shim full verify caught the refused bind | PLAN-DEFECT | one failed verify plus one failed single-target rerun, cause-fixed before the passing verify
V | M5's fallback removal left init unable to resolve instance-path probes (ps2d's keyboard source, uartd's uart source): class discovery lists classes, not paths, so every boot burned the full 10 s probe budget and printed 'not ready' - no assertion pinned the probe answer line, so the both-arches verify stayed green; found while reconciling the merge | UNGUARDED | one merge-round investigation plus the probe_ready fix in the merge commit
