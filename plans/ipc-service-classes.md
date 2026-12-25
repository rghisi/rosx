# IPC service classes — `class/instance` names, kernel-side discovery, an `ipc` tool

> **Status:** planned (2026-12-20). Written against `main@32f3a7f`. Nothing in this plan is built yet.
> **Origin:** the flat bind names (`IP`, `NE2K`, `TCP`, `BLOCKD`, ...) couple every client to one hardcoded instance and allow exactly one daemon of each kind. An `ipd` per IP network, and an `iprouterd` that uses them, cannot exist under flat names.
> **Evidence base:** `kernel/src/ipc/ipc_manager.rs`, `kernel/src/lifecycle/{mod,adapters}.rs`, `kernel/src/syscall/{ipc,hosts,user_memory}.rs`, `kernel/src/kstatsd.rs`, `kernel/src/task_manager.rs`, `system/src/{syscall_numbers,kstats,irq,boot_plan}.rs`, `usrlib/src/syscall.rs`, `docs/architecture/{ipc-and-futures,syscall-edge,design-review-checklist}.md`, `docs/decisions/service-provisioning-and-consumer-launch.md`; call-site counts from `grep` at `main@32f3a7f` (table below).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/ipc-and-futures.md`, `docs/architecture/syscall-edge.md` and `docs/architecture/exit-status-and-ownership.md` first.

## Goal

A. Service names become `class/instance` (`ethernet/ne2k0`, `ip/ip0`, `tcp/tcp0`). The kernel validates only the name syntax. It has no class or protocol table: a class exists while at least one service in it is bound, and a new protocol needs no kernel change.
B. Two read-only syscalls, `ipc_list_classes` and `ipc_list_services(class)`, and a diagnostic `ipc` app (`classes`, `ls [class]`, `tree`) built on them. Instance allocation (`bind_instance`) and class connection (`connect_class`) are `usrlib` policy.
C. A dead daemon's name is released: the registry entry, the binding and its mailbox go when the binder's group dies, so a restarted daemon can rebind the same name and the list never shows a dead service.

Not changed: no new `unsafe` is expected, the 486 floor, the wire format of every `protocol/*` message. Changed on purpose: `system` gains two syscall numbers and one row layout, and `system::irq::SOURCE_NAMES`, `system::kstats::KSTATSD_SERVICE_NAME` and every `protocol/*` `SERVICE_NAME` change value. The user approved this ABI addition when approving this plan.

## Today

Verified by reading the code at `main@32f3a7f`:

- `IpcManager` (`kernel/src/ipc/ipc_manager.rs`) holds `registry: BTreeMap<String, IpcBindingHandle>`, `bindings` and `connections` arenas and `by_client: BTreeMap<TaskHandle, Vec<IpcConnectionHandle>>`. `IpcServerBinding` holds only a `mailbox_handle`; `IpcConnection` holds `server_mailbox`, `client_mailbox`, `client_task`.
- `bind_service(&str)` rejects a taken name with `AlreadyBound`, validates nothing else and takes no caller. `connect(&str, caller)` is the only path that names the caller.
- Nothing removes a `registry` entry: no `registry.remove` or `retain` in `kernel/src`. A dead daemon's name stays bound, its binding and mailbox leak.
- The death hooks: `TaskLifecycle::teardown` (`lifecycle/mod.rs`) calls `discarder.discard(task, ..)` (adapter `TaskResourceDiscarder`, which runs `close_connections_of`) on every `Exit` and `Kill`, and `groups.release(group)` (adapter `GroupReleaser`) when the group has no live member.
- `remove_task` runs when a task terminates (`scheduler.rs:164`, `kernel.rs:174`, `kernel_ports.rs:62`), so `TaskManager::get_group(handle)` returns `None` for a terminated binder. This is why the owner is recorded as a `GroupId`, not a `TaskHandle` (decision `ipc-registry-owner-is-a-group`).
- `KSTATSD` is bound by the kernel itself (`kernel/src/kstatsd.rs:53`), with no user task behind it. The kernel delivers IRQ events by name through `ipc::deliver_to_service(system::irq::SOURCE_NAMES[irq], ..)` (`platform/interrupt.rs:115`); drivers bind those names.
- `kstatsd` already joins task to group for `ps` (`TaskManager::snapshot_processes`, pid = `GroupId` value). `ps` reads the process table over IPC; no syscall returns a table today.
- `UserMemory` (`kernel/src/syscall/user_memory.rs`) already has `write_bytes_mut`, `write_u32`, `read_str`. `usrlib::Syscall::ipc_bind`/`ipc_connect` pass the name through `kernel_box` and `raw_syscall`.

Call-site counts (commands in the impl log, recorded by M0):

| What | Count |
|---|---|
| `Syscall::ipc_bind(` call sites (excluding the definition) | 14 |
| `Syscall::ipc_connect(` call sites (excluding the definition) | 23 |
| `protocol/*` `SERVICE_NAME` consts | 9 (`tcp`, `net`, `ip`, `input`, `block/manager`, `ata`, `vfs`, `pci`, plus `SOURCE_NAME_PS2KEYBOARD`) |
| `KSTATSD_SERVICE_NAME` | 1 (`system/src/kstats.rs`), users: kernel `kstatsd.rs`, `apps/ps`, `apps/mem` |
| Inline literals in apps | `RANDOM` ×5 (shell ×2, threads, ping, randomd), `PING` ×2, `BULKECHO` ×2, `ATA_SERVICE` in `apps/blockd/src/provider.rs` |
| `attach ATA` arguments in the arch mains | 2 (`arch/x86/x86_{64,32}/src/main.rs`) |
| `boot_plan` `service` probes naming a binding | 12 hits in `system/src/boot_plan.rs` (plus `ne2kd NE2K` and `ps2d PS2KEYBOARD`) |
| IRQ source names | 16 (`system::irq::SOURCE_NAMES`) |
| Kernel call sites | 17 `bind_service(`, 18 `.connect(`, 8 `deliver_to_service(` (mostly kernel tests) |
| Integration log markers that wait on a name | `[IPD] bound IP`, `[TCPD] bound TCP` in `tests-integration/src/shared.rs` |

**Unverified:** what a `send` on a connection does after its server is gone. M0 pins it; it decides whether M1 must add an error path.
**Unverified:** that `GroupReleaser::release` runs once per group on both `Exit` and `Kill`. M0 pins it with a unit test.

## Design

**Names.** A service name is `class/instance`: exactly one `/`, both segments non-empty, ASCII alphanumerics plus `-` and `_`, at most 32 bytes in total. The kernel checks this at `bind` and answers a new error for a bad name (`IpcInvalidName`, error code in `system::error`); `connect` of an invalid name answers `ServerNotFound`. The charset allows upper case so that aliases like `legacy/IP` work in M1–M4; M5 may narrow nothing.

**Registry.** `registry` keeps its type. `IpcServerBinding` gains `owner: Option<GroupId>` (`None` = kernel-hosted). `bind_service(service, owner)` takes the caller's group. This is the only new tracked data. `IpcConnection` gains nothing: a link's target is found by scanning `bindings` for the matching `server_mailbox`.

**Unbind.** `IpcManager::unbind_group(group)` removes every registry entry whose binding's owner is `group`, removes the binding and its mailbox (parked accepts abandoned through the existing `mailbox_manager` removal, as `disconnect` does for client mailboxes), and runs from `GroupReleaser::release`. O(registry) under the existing IF=0 section; the bound is the registry size, and a test with 1000 entries pins it (checklist §3). The trigger is the group's death, not the binder task's: a thread that exits before its siblings keeps the name, which matches `ps` showing the process alive. Connections held by clients to the dead server stay until the client closes them; a `send` on one answers an error, never a write into a freed mailbox (M0 settles whether this already holds).

**Listing.** `IpcManager::classes()` walks the sorted `registry` keys and yields each distinct first segment. `IpcManager::services(class)` yields one row per key in the class: path, owner group (0 for `None`), state, and links. A service's links: for each connection in `by_client` whose client task is in the owner's group (join through `TaskManager::get_group` under one `IrqCell` section, as `kstatsd` does), resolve the target by scanning `bindings` for `server_mailbox`, then scan `registry` for the path. O(clients × bindings × registry); rare call, no tables. Nothing here allocates a class table or a counter.

**Syscalls.** `SyscallNum::IpcListClasses = 46`, `IpcListServices = 47` (`system/src/syscall_numbers.rs`). Row layout in a new `system/src/ipc_registry.rs` in the style of `system::kstats`: a version byte, a count, a fixed stride, fixed-size NUL-padded path fields (32 bytes), owner `u32`, state `u8` (`bound`, `kernel`), a link count and a bounded array of link paths (cap 8, with an overflow flag). The caller passes a buffer and its length; the call writes what fits and returns the size needed, so a short buffer is retried. `decode` stays pure; the `UserMemory` adapter owns the buffer write (`write_bytes_mut`); `hosts.rs` owns the `services()` call (`syscall-edge.md`). The `ipc` app handles a path that vanished between two calls.

**usrlib policy.**
- `bind_instance(class, stem)` tries `stem0`, `stem1`, ... and retries only on `AlreadyBound`. Any other error returns at once. The number has a cap (default 16, recorded in `docs/decisions/ipc-instance-number-cap.md`). A daemon may instead take a fixed name from `--name`, which fails loudly if taken.
- `connect_class(class)` lists the class, connects to the first service and retries on `ServerNotFound`. A specific instance is chosen with an explicit path (`ipd --link ethernet/ne2k1`).
- Until M5, `Syscall::ipc_bind`/`ipc_connect` prefix a slashless name with `legacy/`. The kernel knows no aliases.

**Kernel-owned names.** `KSTATSD` becomes `kstats/kstatsd0` (owner `None`). `SOURCE_NAMES` becomes `irq/irq0` ... `irq/irq15`; the delivery path reads the constant, so it needs no other change.

**Known limits (stated, not fixed).**
- Instance numbers are start-order, lowest free, and reused after a daemon dies: a path is not a stable device identity.
- The kernel cannot police which protocol a task speaks under a class. A rogue task can bind into any class, as with the flat names today.
- Links are per owning group, not per binding: a daemon with two bindings shows the same links on both.
- The tree is not an atomic snapshot.

**Invariants kept (design-review).** Kernel stays `no_std`, depends only on `system` (checklist §1). `handle_syscall` only routes; `decode` is pure; `UserMemory` owns user addresses (`syscall-edge.md`). The kernel never interprets IPC payloads. Futures and IPC stay notification-driven. A resource-creating path (`bind`) lists every releasing path (checklist §2): group release is the only one, plus the failed-bind path that must not leak the mailbox. Validation happens once, kernel-side; user space carries paths and does not re-check them. A new app ships its help spec (`cli-help.md`). **Unsafe/baseline:** none expected; any `unsafe` token, comment or lint attribute added follows `record-unsafe-or-baseline-raise`, recorded in the impl log.

## Milestones

### M0 — pin the behaviour
On the unchanged code, add kernel unit tests (in `ipc_manager.rs` and `lifecycle/adapters.rs`) that pass today:
- bind then connect succeeds; a second bind of the same name answers `AlreadyBound`; connect to an unbound name answers `ServerNotFound`.
- a name with no `/`, several `/` or an empty segment binds today (pins the missing validation).
- the registry entry survives the binder's `Exit` and its `Kill`, and a rebind after the binder's death answers `AlreadyBound` (pins the missing unbind).
- what `send_message` answers on a connection whose server mailbox is leaked (settles the first **Unverified:**).
- `GroupReleaser::release` runs once per group on `Exit` and on `Kill` (settles the second).
- Record the call-site counts of the table above in the impl log with the commands that produced them.
Gate: `cargo test -p kernel -- --test-threads=1` green; `cargo xtask check` green; each test names the behaviour it pins and is changed, not deleted, by a later milestone.

### M1 — owner, syntax, unbind, `bind_instance`
- `system::error`: `IpcInvalidName` (additive code).
- `IpcServerBinding.owner: Option<GroupId>`; `bind_service(service, owner)` validates the syntax and takes the caller's group (`hosts.rs` passes `current_group_owner()`; `kstatsd` and tests pass `None` or a spawned group).
- `IpcManager::unbind_group(group)`, called from `GroupReleaser` through a new narrow port next to `ForReleasingGroupResources`. Tests: a restarted daemon rebinds the same name; two groups' bindings are independent; a thread exiting before its siblings keeps the name; 1000-entry bound test; the M0 tests that pinned the old behaviour flip.
- Rename the 17 kernel `bind_service`/18 `.connect(` test sites and the kernel-side `kstatsd` bind and `SOURCE_NAMES` to class names.
- `usrlib`: `bind_instance`, `connect_class` (the latter needs M2; its stub lands in M2), and the `legacy/` prefixing in `ipc_bind`/`ipc_connect`. `bind_instance` is generic over a bind function so tests inject a fake: two binders get distinct instances, a freed number is reused, the cap stops the loop, a non-`AlreadyBound` error returns at once, a made-up class name works (pins that the kernel knows no class).
Gate: `cargo test -p kernel -- --test-threads=1`, `cargo test -p usrlib`, `cargo xtask check`, and `cargo xtask test` smoke of a booted shell on both arches (the `legacy/` shim keeps every daemon working).

### M2 — list syscalls
- `system`: syscall numbers 46 and 47, `ipc_registry.rs` row layout with encode/decode and round-trip tests.
- Kernel: `decode` arms (pure), `IpcHost` methods, `UserMemory` buffer write, `hosts.rs` implementation, pure scans in `IpcManager` (`classes`, `services`). Fake-host unit tests for the syscall edge; scan tests: classes derived from keys, class vanishes with its last service, links resolved by mailbox scan, a link to a vanished path, short buffer returns the needed size.
- `usrlib`: `ipc_list_classes`, `ipc_list_services` with the retry-on-short-buffer loop, and `connect_class`.
Gate: `cargo test -p kernel -- --test-threads=1`, `cargo test -p system`, `cargo test -p usrlib`, `cargo xtask check`.

### M3 — the `ipc` app
`apps/ipc`: `classes`, `ls [class]`, `tree`, `help` (spec per `cli-help.md`, answered before any other work). `tree` is built client-side from repeated calls and tolerates a link to a vanished path. Add it to the ROM and the boot-disk layout like `ps`. Integration tests on both arches: boot, list shows the plan's services under their `legacy/` names, `ipc ls` of a class, `tree` shows `ipd -> ne2kd` after `start_ipd`, `help` output.
Gate: `cargo xtask test` (integration on x86_64 and `ROSX_ARCH=x86_32`), `cargo xtask check`.

### M4 — migrate one protocol at a time
Order and target names (a protocol per commit, each leaves the gate green): `block` (`block/blockd0`, with `provider.rs` `ATA_SERVICE`), `ata` (`ata/atad0`), `pci` (`pci/pcid0`), `ethernet` (`ethernet/ne2k0`), `ip` (`ip/ip0`), `tcp` (`tcp/tcp0`), `vfs` (`vfs/vfsd0`), `input` (`input/inputd0` and `input/ps2keyboard0`), `kstats` (`kstats/kstatsd0`), `irq` (`irq/irq0`..), then the demo names (`random/random0`, `ping/pong0`, `bulk/echo0`). For each: the `protocol/*` `SERVICE_NAME` becomes the class, the daemon binds with `bind_instance`, clients connect with `connect_class`, the boot-plan probe, the arch-main `attach` arguments, `apps/init`'s probe, the shell/launcher and `tests-integration` markers follow. `system::boot_plan` probes and its tests (25 name hits) change with the protocol that owns them.
Gate: per protocol, `cargo xtask check` and the integration suites that touch the protocol on both arches.

### M5 — remove the aliases, update the docs
Delete the `legacy/` prefixing in `usrlib`. Update `docs/architecture/{network-and-ip,ipc-and-futures,boot-plan,disk-and-blockd,syscall-edge}.md` and the open items they name; update `docs/decisions/service-provisioning-and-consumer-launch.md` (a service manager now has `connect_class`/list to build on). Delete the two `docs/todo` entries this plan completes, if any.
Gate: `cargo xtask check`; `grep -rn '"legacy/' .` finds nothing outside this plan and decision records.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head, with the verdict taken from the log files.

## Out of scope

- A standard `describe` protocol and command: `docs/todo/ipc-describe-command.md`.
- A `/sys` projection and a `kipcd` service: `docs/todo/ipc-sys-projection-and-kipcd.md`.
- `iprouterd` and multi-NIC support: `docs/todo/iprouterd-and-multi-nic.md`.
- Stable device identity for instance numbers: `docs/decisions/ipc-instance-numbers-are-not-device-identity.md`.
