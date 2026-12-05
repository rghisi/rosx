# Syscall host seam — decode, dispatch and result delivery without the kernel globals

> **Status:** done on branch `plan-syscall-host-seam` (2026-12-04, PR #208); evidence log and review round in `plans/syscall-host-seam-impl.md`. Written 2026-12-04 against `main@08ff6c7` (the task lifecycle extraction, PR #207, is merged).
> **Origin:** item 2 of the kernel coupling survey that followed PR #205 (`docs/architecture/design-review-checklist.md`). Item 1 is `plans/task-lifecycle-extraction.md`.
> **Evidence base:** a read of `kernel/src/syscall.rs`, `kernel/src/future/mod.rs`, `kernel/src/ipc/message_future.rs`, `kernel/src/kernel.rs` and the two `arch/*/src/cpu.rs` call sites. Function and arm names are cited instead of line numbers, because `syscall.rs` changes often; re-verify every claim before editing. Nothing here was built or run by the author of this plan. Claims the author could not prove are marked **unverified** and routed to the milestone that must prove them.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md` and `docs/architecture/design-review-checklist.md` first.

## Goal

The syscall layer is a thin, testable edge: it decodes the five raw registers into a typed request, hands the request to a small per-domain trait, and encodes the answer back into a register. Unit tests drive every syscall through fakes of those traits, with no `kernel()`, no `services()` and no real user memory. The `#[cfg(not(test))]` walls around the file disappear.

Two changes carry this:

- **A. Future result delivery by the future itself.** `WaitFuture` stops downcasting to `IpcMessageFuture` and `TaskCompletionFuture`. Each future reports its own result. A new future kind then needs no edit in `syscall.rs`.
- **B. A host seam.** `handle_syscall` splits into decode, a per-domain host trait and an encode step. A user-memory port isolates the raw-pointer reads and writes.

Behaviour on both architectures does not change: every register value returned to user space stays bit-identical. This is a refactor. There is no ABI change, no change in `system/` or `protocol/*`, and no change in `usrlib`.

## Today

- `kernel::syscall::handle_syscall(num, arg1, arg2, arg3) -> usize` is called by the trap handlers in `arch/x86_64/src/cpu.rs` and `arch/x86_32/src/cpu.rs`. It is one `match SyscallNum` with about 40 arms. Almost every item in `syscall.rs` is `#[cfg(not(test))]` (21 attributes), so `cargo test -p kernel` compiles none of the syscall code. No unit test can call it.
- Each arm mixes four jobs:
  1. decoding registers (`FutureHandle::from_packed(arg1)`, `Layout::from_size_align(arg1, arg2)`);
  2. reading the caller from `kernel().execution_state.current_task()` and resolving its group through `services().task_manager`;
  3. calling a manager through `services()` or `kernel()`;
  4. encoding the result (`handle.pack()`, `ErrorCode::from(e).to_reg()`, `u64::MAX as usize`).
- Raw user pointers are dereferenced inline in about a dozen arms: `Print`, `WaitFuture` (writes `Message` or `i32`), `LoadElf`, `IpcConnect`, `IpcBind` (through `take_kernel_box`), `IpcSendMessage`, `IpcDataWrite`, `IpcDataRead`, `RomMap`, `WaitsetWait`, `PortIn`, `PortInBlock` and `PortOutBlock`.
- `WaitFuture` downcasts the consumed future: `IpcMessageFuture` to write a `Message` or map an error, `TaskCompletionFuture` to write an `i32` status. The generic syscall edge knows the concrete future types.
- `Kernel` carries two production-only fields, `port_io` and `port_pool`, both `#[cfg(not(test))]`, only because the syscall file reads them. `KConfig` holds them unconditionally.

## Design

### A. Future result delivery

Add a default method to the `Future` trait (`kernel/src/future/mod.rs`):

```rust
pub(crate) enum FutureReport {
    Nothing,
    Message(Message),
    Status(i32),
    Failed(ErrorCode),
}

pub trait Future: Send + Sync {
    fn report(&self) -> FutureReport { FutureReport::Nothing }
}
```

- `IpcMessageFuture::report` returns `Message(m)` for `Ok(m)` and `Failed(ErrorCode::from(e))` for `Err(e)`, using the existing `result()`.
- `TaskCompletionFuture::report` returns `Status(self.status())`.
- `TimeFuture`, `WaitsetFuture` and test futures use the default `Nothing`.
- `WaitFuture` consumes the future and then does one `match future.report()`:
  - `Nothing` returns `0`.
  - `Message(m)` writes `m` to `out_ptr` when `out_ptr != 0` and returns `0`; with `out_ptr == 0` it still returns `0`.
  - `Status(s)` writes `s` when `out_ptr != 0` and returns `0`.
  - `Failed(code)` returns `code.to_reg()` and writes nothing.

This reproduces today's three outcomes exactly, including the case where a failed `IpcMessageFuture` ignores `out_ptr`. `ErrorCode` lives in `system`; the kernel already depends on it. `FutureReport` is a kernel-internal type and does not touch the wire.

The `is_waitset` check that precedes the wait stays in the registry (`FutureRegistry::is_waitset`). Moving it is survey item 3.

### B. The host seam

New directory `kernel/src/syscall/` replacing `syscall.rs` (keep `pub mod syscall;` and `kernel::syscall::handle_syscall` so both `arch/*/src/cpu.rs` call sites stay unchanged):

| File | Holds |
|---|---|
| `syscall/mod.rs` | `handle_syscall`, the top-level split by domain, the production wiring |
| `syscall/user_memory.rs` | the `UserMemory` port and its production adapter |
| `syscall/process.rs` | `Print`, `Sleep`, `Now`, `Spawn`, `Yield`, `Exit`, `LoadElf`, `Kill` |
| `syscall/futures.rs` | `WaitFuture`, `IsFutureCompleted`, `Waitset*` |
| `syscall/memory.rs` | `Alloc`, `Dealloc` |
| `syscall/ipc.rs` | `Ipc*` |
| `syscall/rom.rs` | `RomMap`, `RomRelease` |
| `syscall/port.rs` | `Port*`, `Irq*` |

Each domain file has the same three parts:

1. a request enum with typed fields (`FutureHandle`, `Layout`, `IpcConnectionHandle`, `UserAddr`) and a pure `decode(num, a1, a2, a3) -> Decoded`, where `Decoded` is `Request(...)` or `Reply(usize)` for the arms that answer from the registers alone (invalid packed handle, bad layout);
2. a small host trait with only the operations that domain needs;
3. `fn handle<H: Host>(host: &H, user: &impl UserMemory, request: Request) -> usize`.

`handle_syscall` matches `SyscallNum`, picks the domain, and calls `handle` with the production host and the production user-memory adapter. Dispatch uses **generics, not `dyn`** (D3): the syscall path is hot on a 486, and static dispatch costs nothing.

#### Ports

`UserMemory` is the only place that dereferences a user address:

```rust
pub(crate) struct UserAddr(usize);

pub(crate) trait UserMemory {
    fn read_bytes(&self, at: UserAddr, len: usize) -> &[u8];
    fn read_message(&self, at: UserAddr) -> Message;
    fn write_message(&self, at: UserAddr, message: Message);
    fn write_u32(&self, at: UserAddr, value: u32);
    fn write_i32(&self, at: UserAddr, value: i32);
    fn write_bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8];
    fn read_words(&self, at: UserAddr, count: usize) -> &[u16];
    fn write_words_mut(&self, at: UserAddr, count: usize) -> &mut [u16];
    fn take_boxed<T>(&self, at: UserAddr) -> T;
    fn write_wait_event(&self, at: UserAddr, event: WaitEvent);
    fn write_rom_ref(&self, at: UserAddr, view: RomRef);
}
```

The names are indicative; the agent shapes the exact method set while writing the handlers. Rules: validate once, kernel-side (design checklist); the adapter holds every `unsafe` that dereferences a user address, one block per method, each with the 6-line `///` linking its rationale; handlers contain no `unsafe`. The test fake is backed by a plain `Vec<u8>` arena and records writes.

The per-domain host traits are small and named like the existing ports (`For...` or `...Host`; follow the neighbours). The indicative shapes:

```rust
trait ProcessHost {
    fn current_task(&self) -> TaskHandle;
    fn caller_group(&self) -> Option<GroupId>;
    fn now(&self) -> u64;
    fn sleep(&self, millis: u64) -> Result<(), ()>;
    fn spawn(&self, entry: usize) -> Option<FutureHandle>;
    fn load_elf(&self, name: &str, elf: &[u8], args: Vec<u8>) -> Result<FutureHandle, ElfError>;
    fn kill(&self, completion: FutureHandle) -> Result<(), KillError>;
    fn task_yield(&self);
    fn terminate(&self, status: i32) -> !;
}
```

- `FuturesHost`: `is_waitset`, `wait_future`, `is_completed`, `wait_waitset`, `create_waitset`, `attach`, `detach`, `drop_waitset`.
- `MemoryHost`: `alloc_for_caller_group(layout)`, `dealloc_owned(ptr, layout)`.
- `IpcHost`: connect, disconnect, bind, send, receive_async, accept_async, write_data, read_data, release_data. Each takes the caller from the host, not from the request.
- `RomHost`: `map(group)`, `release(group)`.
- `PortHost`: `authorize_*`, `port_io` reads and writes, `acquire`, `release`, `irq_subscribe`, `irq_clear`.

Each production host is a zero-sized struct (`KernelProcessHost` and so on) in `syscall/mod.rs` or a `syscall/hosts.rs`. It forwards to `kernel()` and `services()`. **Those globals stay in this PR**, behind the seam; retiring them is survey item 1C. `current_group_owner()` becomes a host method, so the "group or `FutureOwner::Kernel`" rule exists once.

`Kernel::port_io` and `Kernel::port_pool` move into `KernelPortHost` (built from `KConfig` in `Kernel::new`) or stay on `Kernel` but lose the `cfg(not(test))`. **Unverified:** why they are `cfg(not(test))` (`git log -S` shows the attribute predates this work). M0 must find out before M3 removes it.

### Order-sensitive arms (the traps)

A pure decode must not change when things happen. These arms have an order that the code relies on; the handler keeps it:

- **`LoadElf`:** `arg1 == 0` returns `u64::MAX as usize` first. Then the boxed ELF slice is taken (`take_kernel_box`, which **frees the block**) *before* the argument-length and blob checks. A rejected call must still free the box. Decode may carry the three addresses but must not take the box; the handler takes it first, then validates.
- **`IpcConnect` and `IpcBind`:** the boxed service name is taken (and the cell freed) before the manager call, on every path.
- **`WaitFuture`:** invalid handle returns `0`; a waitset handle returns `WaitsetLeafRequired`; only then does it block. A blocked call resumes after a context switch, so nothing may hold a borrow across `host.wait_future`.
- **`Exit`:** returns `ExitCodeOutOfRange` for a bad code and **diverges** otherwise.
- **`Sleep`:** the `owner` comes from the caller's group; `Err` maps to `FutureCapacityExhausted`.
- Unknown syscall numbers return `0`. Keep that.

### 32-bit hazards

`u64::MAX as usize` is `0xFFFF_FFFF` on x86_32. Keep the expression, not a named constant that changes meaning. Registers are `usize`. No `AtomicU64`, no floating point, no `cpuid`.

## Decisions taken

- **D1 — A first, B second.** A is small, standalone and valuable by itself. It lands first so B starts from a `WaitFuture` without downcasts.
- **D2 — Per-domain traits, not one `SyscallHost`.** One trait with 40 methods forces every fake to implement 40 methods; the checklist asks for small traits. The cost is eight files; that is accepted.
- **D3 — Generic dispatch.** `handle<H: ...>`, not `&dyn`. The production host is zero-sized, so the monomorphized code equals today's inline calls. Test hosts are plain structs.
- **D4 — Globals stay behind the seam.** The production hosts call `kernel()` and `services()`. This PR makes the syscall layer testable; it does not retire the locator.
- **D5 — Return values stay `usize`.** No `SyscallOutcome` type. Error mapping stays `ErrorCode::to_reg()`. A typed outcome is a later improvement and would touch the arch trap handlers.
- **D6 — `Exit` stays a diverging host call.** The fake for `terminate` panics with a recognisable message or records and `unreachable!()`s; the unit test uses `#[should_panic]` or a catch. The agent picks the lighter option and records it.

## Verification principles

- Each commit passes `cargo xtask check`, run per commit with output captured to a file and the exit code recorded (`cargo xtask check > out.log 2>&1; echo $?`). Never read a verdict from a truncated tail.
- The final head also passes `cargo xtask verify` on a quiet host. Follow `AGENTS.md` Toolchain notes: run it alone, confirm no `qemu-system-x86` process and a low load average first, capture the log to a file, read the verdict from the stage list.
- Every syscall is exercised by integration suites on both architectures (the shell, IPC, ELF-launch, `ctrl_c`, port and ATA suites). That evidence, not the unit tests, proves the register values are unchanged.

## Milestones

One commit each, bare imperative subjects, no prefix. After each commit run the retro step-end mode (`.opencode/skills/retro/SKILL.md`) and append friction events to `plans/syscall-host-seam-impl.md`.

### M0 — Find out what blocks the syscall file under test

Spike, then pin.

1. Remove the `#[cfg(not(test))]` attributes from `syscall.rs` locally and run `cargo test -p kernel -- --test-threads=1`. Record every compile error and why each attribute existed (missing `Kernel` fields, `print`, `PortIo` stubs, 32-bit-only code). This answers the unverified claim about `port_io`/`port_pool`.
2. If the file compiles in test mode, add characterisation tests that call the real `handle_syscall` for the arms that need only host-valid pointers (`Now`, `Alloc`/`Dealloc`, `IsFutureCompleted`, `WaitsetCreate`/`Attach`/`Detach`/`Drop`, `Kill` errors, unknown number). Host pointers are valid `usize` values on the 64-bit test host, as the existing `ElfProgram` tests in `task.rs` already rely on. They use the stub kernel already built in `kernel.rs`'s `pub(crate)` test module.
3. If it does not compile, write the finding in the impl log and keep M0 as a table of the current return values, extracted by reading each arm, to check against later. Do not add a test-only production surface to force it.

Commit only what passes the gate. The tests must pass unchanged after M3; that is the proof of neutrality.

### M1 — Futures report their own result (change A)

1. Add `FutureReport` and the default `report` to `Future`; implement it for `IpcMessageFuture` and `TaskCompletionFuture`.
2. Rewrite the `WaitFuture` arm to `match future.report()`. Delete the two `downcast_ref` calls and the now unused imports of the two future types from the syscall file.
3. Unit tests in the `future` and `ipc` modules: `report` of each kind in each state (message ready, error set, status stamped, default `Nothing`).
4. If M0 produced a test that calls `WaitFuture`, it passes unchanged.

Gate: `cargo xtask check`.

### M2 — The `UserMemory` port

1. Add `syscall/user_memory.rs` with the trait, the production adapter and a test fake.
2. Move every `unsafe` that dereferences a user address into the adapter, one block per method, each with the short `///` linking a rationale. Check `docs/rationale/` for an existing page; if none fits, add `docs/rationale/user-memory-access.md` with the invariants (alignment, length, who validated, why the kernel trusts the pointer today: no MMU separation of user and kernel).
3. `take_kernel_box` becomes `UserMemory::take_boxed`.
4. Handlers in the still-single `handle_syscall` call the adapter. Behaviour is unchanged.
5. Update the `unsafe` baseline. The count in `kernel` should fall or hold. If `check-style` reports a decrease, run `cargo xtask check-style --update-baseline` and commit `xtask/style-baseline.txt` in the same commit. Never pass `--allow-increase`. New files count only after `git add`.

Gate: `cargo xtask check`.

### M3 — Domain split, decode and hosts (change B)

Land one domain per commit, in this order, so each is small and reviewable. Every commit leaves the other domains in the old `match` until its turn.

1. `futures` (smallest, already touched by M1).
2. `memory`.
3. `rom`.
4. `port` (including `Irq*`; this commit removes the `cfg(not(test))` on `Kernel::port_io`/`port_pool` if M0 allows it).
5. `ipc`.
6. `process` (largest, with `LoadElf`, `Exit` and the divergence).

Per domain: the request enum and `decode`; the host trait; `handle`; the production host; unit tests with a recording fake host and the `UserMemory` fake.

- Tests for each arm: the happy path, each error mapping (assert the exact `ErrorCode`), an invalid packed handle, and the order-sensitive traps above. For `LoadElf`, a test that a rejected call still frees the boxed ELF cell (the fake counts `take_boxed` calls).
- `handle_syscall` becomes a short `match` that builds the production host and calls the domain function.
- The last commit deletes the old `match` and every `#[cfg(not(test))]` left in `syscall/`.

Gate per commit: `cargo xtask check`. After the last commit also run the `cargo xtask test --skip-integration` unit stage and confirm the kernel test count rose by the number of new tests.

### M4 — Documentation

1. In `docs/architecture/`, find the file that describes the syscall edge (grep `handle_syscall`, `SyscallNum` and `take_kernel_box` in `docs/` and `AGENTS.md`). Describe the decode, host and `UserMemory` split and the rule "the syscall file contains no `unsafe` and no `services()`".
2. If the docs describe `WaitFuture` as downcasting, describe `Future::report`.
3. Answer the seven review questions of the design checklist in the PR description.

Gate: `cargo xtask check`.

### V — Merge evidence

1. Confirm a quiet host.
2. `cargo xtask verify > <scratch>/verify.log 2>&1; echo $?`; read the stage list in the log. A truncated log means the suite never ran.
3. Quote the per-arch results of the suites that touch syscalls (shell, IPC, ELF launch, `ctrl_c`, ATA, `ne2k`, port suites) with exact commands.
4. If `[IRQGUARD]` appears in a boot log, stop: the seam changed an interrupt property.

## Risks

- **A blocked syscall holds nothing.** `wait_future` and `wait_waitset` switch context and resume later. A handler or host must not keep a `KernelCell` borrow across them. The current code obeys this by calling `services()` again after the wait; keep that.
- **IF=0.** The syscall path runs with interrupts off; the refactor adds no loop and no allocation. `Vec::from(blob)` in `LoadElf` already allocates; leave it.
- **Test-only surface.** A host trait with only a fake implementation is not allowed; every trait has a production host in the same commit as its handler.
- **Behaviour drift in error mapping.** A wrong `ErrorCode` returns a different number to user space. Table tests assert each mapping. Also grep `usrlib` for every code `usrlib` decodes to confirm nothing depends on a value the table changes.
- **User-memory validity.** Today the kernel trusts user pointers. The adapter keeps that trust and records it in the rationale page; adding validation is a behaviour change and out of scope.
- **Binary size on x86_32.** Generic dispatch can duplicate code if a handler is instantiated twice. Each handler has one production host, so there is one instance. Compare the release kernel size before and after on both arches and record it; a rise over a few hundred bytes needs an explanation. The manual comparison itself is retired after PR #208 (maintainer waiver, review reply 4807738170): see `docs/todo/replace-kernel-size-audit.md`.

## Out of scope

Each is a separate PR from the survey:

- The waitset split and the narrowing of `ForNotifyingFutures` (item 3). `FutureRegistry::complete_ipc_message` still downcasts; this plan touches only `WaitFuture`.
- `ForGroupMemory` (item 4) and the `services()` locator (items 1C and 5). The production hosts still call the globals.
- Validating user pointers, or a typed `SyscallOutcome`.
- Changes to `system::syscall_numbers`, `ErrorCode` or `usrlib`.

If the work finds a related issue, write a `docs/todo/` file; do not widen this PR (checklist, section 8).

## Definition of done

- `syscall/` contains no `unsafe`, no `services()` and no `kernel()` outside the production host structs, and no `#[cfg(not(test))]`.
- `WaitFuture` has no downcast; a new `Future` kind needs no change in the syscall layer.
- Every syscall has a unit test through a fake host; each order-sensitive trap has its own test.
- The M0 characterisation tests pass unchanged on the last commit.
- `cargo xtask check` is green on every commit; `cargo xtask verify` is green on the final head, with evidence in the PR.
- The `unsafe` count in `kernel` does not rise, except by review-approved, test-only blocks, each carrying a decision record written through the gate's own `check-style --update-baseline --allow-increase`; the release kernel size on both arches is recorded.
- `plans/syscall-host-seam-impl.md` holds the evidence and friction logs, and the PR description follows `.github/pull_request_template.md`.
