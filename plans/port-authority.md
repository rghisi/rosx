# Port authority — the port-grant table as an owned component

> **Status:** proposed. Written 2026-12-06 against `main@bd0a67a` (PRs #207 to #210 are merged).
> **Superseded in part (2026-12-20):** `PortAuthority` and its `PortAcquire`/`PortRelease` calls are folded into the unified I/O authority by `plans/unified-io-windows.md`; the per-access `PortIn`/`PortOut` path described here stays.
> **Origin:** item 6 of the kernel coupling survey that followed PR #205 (`docs/architecture/design-review-checklist.md`). Items 1 to 5 are `plans/task-lifecycle-extraction.md`, `plans/syscall-host-seam.md`, `plans/future-registry-split.md`, `plans/group-memory-port.md` and `plans/kstatsd-host-seam.md`.
> **Evidence base:** a read of `kernel/src/platform/portio.rs`, `kernel/src/syscall/{hosts,port}.rs`, `kernel/src/lifecycle/adapters.rs`, `kernel/src/kernel.rs`, `kernel/src/kconfig.rs`, `arch/x86_64/src/main.rs` and `docs/architecture/disk-and-blockd.md`. Function names are cited instead of line numbers; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/disk-and-blockd.md` (port ownership, `PortAcquire`) first.

## Goal

The set of port grants becomes an owned `PortAuthority` value, built once at boot from the `KConfig` pool and shared by the two things that use it: the port syscalls and the task teardown. No module-level `static GRANTS`. The authorization rules are unit-tested on a fresh authority per test, with no global state to reset. The grant policy leaves `platform/`, which is for HAL traits.

Behaviour does not change: the same error codes for the same requests, the same eight-entry table, the same revoke on `Exit` and `Kill`. This is a refactor. There is no ABI change, no change in `system/` or `protocol/*`, no change in `usrlib`, and no change in the arch crates' `KConfig`.

## Today

`kernel/src/platform/portio.rs` holds four different things:

1. **HAL.** The `PortIo` trait (`read`, `write`, `read_words`, `write_words`) and `PortWidth`. Implemented by `arch/x86-generic` (`X86PortIo`).
2. **Request validation.** `validate_single`, `validate_block`, `validate_pair`, `validate_span`: pure range checks that turn raw register values into `u16` ports, widths and counts, with `PortRequestInvalid` for anything out of range.
3. **Policy and state.** `GrantTable` (eight `Option<Grant>` entries; `acquire`, `release`, `revoke`, `covers`) and `PortRange` pool membership.
4. **A global.** `static GRANTS: KernelCell<GrantTable>` and the free functions that use it: `authorize_single`, `authorize_block`, `authorize_acquire`, `authorize_release`, `revoke`.

Consumers of the global:

- `syscall/hosts.rs`, `KernelPortHost`: calls the four `authorize_*` free functions with `kernel().execution_state.current_task()`, and reads the pool from `kernel().port_pool` and the bus from `kernel().port_io`.
- `lifecycle/adapters.rs`, `PortGrantRevoker`: calls the free function `revoke(task)`.
- Two `kernel.rs` death-path tests (`acquire` before `terminate`/`kill`, then a second task acquires the same range): they call `authorize_acquire` and `authorize_release` on the global.
- `portio.rs`'s own 22 tests, which start with `reset_grants()` (`GRANTS.replace(GrantTable::new())`) because the table is shared.

`Kernel` carries `port_io` and `port_pool` only so the syscall host can reach them through `kernel()`.

Consequences:

- Tests that touch grants must run serially and reset a global; a test that forgets to reset leaks a grant into the next one.
- The teardown path depends on a module static, not on the object the syscall path uses; nothing ties the two together except the shared name.
- OS policy (who may touch which port) sits in `platform/`, the HAL directory (`AGENTS.md`: hardware abstraction in `arch/<platform>/` and traits; policy elsewhere).

## Design

### A. `PortAuthority`

New module `kernel/src/port_authority.rs` (declare it in `kernel/src/lib.rs`):

```rust
pub(crate) struct PortAuthority {
    grants: KernelCell<GrantTable>,
    pool: &'static [PortRange],
}

impl PortAuthority {
    pub(crate) fn new(pool: &'static [PortRange]) -> PortAuthority;
    pub(crate) fn authorize_single(&self, task: TaskHandle, raw_port: usize, raw_width: usize) -> Result<(u16, PortWidth), ErrorCode>;
    pub(crate) fn authorize_block(&self, task: TaskHandle, raw_port: usize, raw_count: usize) -> Result<(u16, usize), ErrorCode>;
    pub(crate) fn acquire(&self, task: TaskHandle, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode>;
    pub(crate) fn release(&self, task: TaskHandle, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode>;
}

impl ForRevokingPortGrants for PortAuthority {
    fn revoke(&self, task: TaskHandle) { self.grants.borrow_mut().revoke(task); }
}
```

- `GrantTable`, `Grant` and the validation functions move into the new module with their tests; the function bodies do not change. The pool is a field instead of a parameter, so `acquire` no longer takes `pool`.
- The `PortIo` trait, `PortWidth` and `PortRange` stay in `platform/portio.rs` (HAL types and the arch-facing config). `KConfig` keeps `port_io` and `port_pool` unchanged, so the two `arch/*/src/main.rs` files do not change.
- `PortAuthority` is `Sync` through `KernelCell` like the other kernel-owned tables. **Unverified:** that `KernelCell<GrantTable>` in a `&'static` struct satisfies `Send + Sync` for `ForRevokingPortGrants`; the first compile answers it. If it does not, wrap the cell the way `kernel_services.rs` does for its leaked cells.
- No new lock: the table is touched only with IF=0, exactly as today. Do not add an `IrqCell`.

### B. Who owns the value

`Kernel::new` builds the authority once: `Box::leak(Box::new(PortAuthority::new(kconfig.port_pool)))`, giving a `&'static PortAuthority`. Then:

- `TaskLifecycle::production()` takes the revoker as an argument (`production(ports: &'static dyn ForRevokingPortGrants)`), and `Kernel::new` passes the authority. `PortGrantRevoker` is deleted.
- The production port host holds the same reference. `KernelPortHost` stops being a unit struct: it becomes `KernelPortHost { authority: &'static PortAuthority, bus: &'static dyn PortIo }` and keeps `kernel().execution_state.current_task()` for the caller (that is the host's job: it is the identity of the caller). `Kernel` exposes the host (or the two references) to `handle_syscall`; follow how the other hosts are constructed in `syscall/mod.rs`. **Unverified:** how `handle_syscall` builds its hosts today (zero-sized structs). If building a host with fields per syscall is costly or awkward, store the authority and bus in `Kernel` as `pub(crate) ports: PortAccess { authority, bus }` and have `KernelPortHost` read them once per call.
- `Kernel` drops its `port_io` and `port_pool` fields if nothing else reads them (`rg 'port_io|port_pool' kernel`). The stub `Kernel` in `kernel.rs`'s tests (`StubPortIo`, `port_pool: &[]`) shrinks with it.
- The two `kernel.rs` death-path tests get the authority from the stub kernel (or build one) instead of the global: `authority.acquire(victim, 0x620, 0x62F)`, then terminate or kill, then `acquire(heir, ...)`.

### C. Tests after the change

- `portio.rs`'s 22 tests move with the grant code. Each builds `PortAuthority::new(POOL)` itself; `reset_grants()` is deleted. Tests can then run in parallel and cannot leak into each other.
- Add: a test that `revoke` through the `ForRevokingPortGrants` face frees the range for another task (the trait path, not the inherent one); a test that two authorities with different pools are independent; a test of table-full (`PortGrantTableFull`) on a fresh authority; a test that a pool that does not contain the range returns `PortRangeNotInPool` for the new field-based pool.
- The lifecycle unit tests keep their recording fake; the adapter-level death-path tests in `kernel.rs` use the authority passed to the stub kernel.

## Decisions taken

- **D1 — One owned value, shared by reference.** Both users hold `&'static PortAuthority`. The alternative, two tables kept in step, is the bug this plan removes.
- **D2 — The pool is a field.** It is set once from `KConfig` and never changes; passing it per call (as today) invites a caller to pass a different pool.
- **D3 — HAL types stay in `platform/portio.rs`.** Only policy and state move. This keeps `x86-generic`'s imports unchanged.
- **D4 — No new lock and no new `unsafe`.** The table keeps today's IF=0 discipline.
- **D5 — `PortGrantRevoker` is deleted, not renamed.** The authority is its own `ForRevokingPortGrants`; a one-line forwarding adapter would be a second spelling.
- **D6 — Arch crates do not change.** `KConfig` fields are untouched.

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with the output captured to a file and the exit code recorded (`cmd > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail.
- The final head also passes `cargo xtask verify` on a quiet host, with the head SHA recorded next to the verdict (`AGENTS.md`, Toolchain notes). Hand-launched suites write their own start and end stamps.
- Ports are on the disk path. The suites that prove them: `ata_identify`, `ata_read`, `ata_write`, `ata_stress`, `blockd_refresh_witness`, `ne2k_smoke`, `ne2k_watch`, `fat_partition_flow`, `ctrl_c` (a killed holder surrenders its ports). Quote exact commands and per-arch results.
- **Port-grant behaviour on a real boot.** `atad` acquires its ranges with `PortAcquire`; the boot log must show the same acquisitions. If a boot log changes, stop.
- The `unsafe` count must not rise; comments are frozen per file and only ratchet down, so do not carry a comment into the new file.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.claude/skills/retro/SKILL.md`) and append friction events to `plans/port-authority-impl.md`.

### M0 — Pin the behaviour and settle the unverified claims

1. `rg 'port_io|port_pool|GRANTS|portio::' kernel arch` and list every reader.
2. Read how `syscall/mod.rs` builds its hosts and how `handle_syscall` reaches `KernelPortHost`; decide between host-with-fields and `Kernel.ports`.
3. List which of the 22 existing tests pin: acquire out of pool, overlap busy, idempotent re-acquire, table full, release of an unheld range, revoke of every entry, revoke then reacquire by another task, single and block authorization at range edges, width validation. Add what is missing, using the current API.
4. Check that the two `kernel.rs` death-path tests assert both the acquire-before and the acquire-after.

Gate: `cargo xtask check`. These tests pass unchanged (apart from the call shape) on the last commit.

### M1 — Move the grant policy to `PortAuthority` and switch every user

This is one commit, because the global and the owned value cannot coexist without a second source of truth, and a type with no production caller is banned.

1. Add `port_authority.rs`; move `GrantTable`, `Grant`, the validation functions and their tests; delete `GRANTS`, the free `authorize_*` functions, `revoke` and `reset_grants`.
2. Build the authority in `Kernel::new`; pass the revoker into `TaskLifecycle::production`; delete `PortGrantRevoker`.
3. Give `KernelPortHost` the authority and the bus; drop `Kernel.port_io` and `Kernel.port_pool` if M0 shows no other reader.
4. Rewrite the two death-path tests and the stub kernel.
5. Update the `unsafe` and comment baselines only if `check-style` reports a decrease.

Gate: `cargo xtask check`; every M0 test passes.

### M2 — New tests and parallel safety

1. Add the tests listed in section C.
2. Confirm the `portio` and `port_authority` tests do not depend on test order: run the module's tests with `--test-threads=4` (`cargo test -p kernel port_authority -- --test-threads=4`) and record the result. The whole kernel suite stays at `--test-threads=1` because of other modules.

Gate: `cargo xtask check`.

### M3 — Documentation

1. `docs/architecture/disk-and-blockd.md` (ports are won through `PortAcquire`): name `PortAuthority` as the owner of grants; keep every invariant word for word.
2. Grep `docs/` and `AGENTS.md` for `GRANTS`, `portio::authorize` and `platform/portio.rs`; update each hit. Files under `plans/` are history.
3. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host. Record the head SHA.
2. `date -Is > verify.start; cargo xtask verify > verify.log 2>&1; echo "exit=$?" >> verify.log; date -Is > verify.end`. Read the stage list; a truncated log means the suite never ran.
3. Quote per-arch results for the suites named above and compare the `[PORT]`/`atad` acquisition lines in a boot log before and after.
4. `[IRQGUARD]` must stay silent.

## Risks

- **Two sources of truth during the move.** Do the switch-over in one commit. Do not keep the static "for the tests".
- **A grant that survives death.** `revoke` must run on both `Exit` and `Kill`. The lifecycle plan pins it with a unit test and `kernel.rs` has the adapter-level tests; both must pass.
- **`Kernel` field removal.** `port_io` and `port_pool` may be read by an arch crate through `pub(crate)`-looking code that is actually `pub`. M0's `rg` covers `arch/`.
- **IF=0.** `PortAcquire` and the `Port*` syscalls run with interrupts off; the table is not locked and must not be touched from an IRQ handler. Do not add a path that does.
- **Test-only surface.** `PortAuthority::new` has a production caller. Test pools and helpers are `#[cfg(test)]`.
- **x86_32.** No atomics wider than 32 bits, no floating point, no `cpuid`.

## Out of scope

- Changing the grant capacity (eight), the error codes or the pool semantics.
- IRQ subscription ownership (`platform/interrupt.rs`), which has its own global table.
- Dead-daemon port reclaim policy beyond today's revoke on death.
- The kstatsd host seam (`plans/kstatsd-host-seam.md`) and the scheduler and resched ports (`plans/scheduler-resched-ports.md`), separate PRs.

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- No `static GRANTS` and no free `authorize_*` function remain; the grant table is a field of `PortAuthority`.
- The syscall host and the lifecycle revoke share one `&'static PortAuthority`.
- `platform/portio.rs` holds only HAL types.
- The grant tests build their own authority and pass at `--test-threads=4`.
- Every M0 test passes on the last commit.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with the head SHA and evidence in the PR.
- The `unsafe` and comment counts do not rise.
- `docs/architecture/disk-and-blockd.md` names the owner.
- `plans/port-authority-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.
