# Four syscall arguments — retire `kernel_box` and `take_boxed`

> **Status:** planned (2026-12-21). Written against `main@1f6812f`. Nothing in this plan is built yet. **Execute only after the plan in PR #243 (`plans/user-memory-copy.md`) has merged.**
> **Origin:** design review of the syscall edge: `usrlib` smuggles Rust fat pointers through `Alloc`ed cells that the kernel reads and frees. The maintainer chose a fourth argument register over `#[repr(C)]` request structs.
> **Evidence base:** `usrlib/src/syscall.rs`, `usrlib/src/arch/*.rs`, `kernel/src/syscall/{mod,process,ipc,user_memory}.rs`, `arch/x86/x86_32/src/cpu.rs`, `arch/x86/x86_64/src/syscall.S`, `arch/riscv/riscv64/src/interrupts.rs`, `docs/architecture/syscall-edge.md`, `docs/rationale/x86_32-int80-entry.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/syscall-edge.md`, `docs/architecture/486-baseline.md` and `docs/architecture/riscv64-virt.md` first.

## Goal

- (A) The syscall ABI carries a number and **four** arguments on all three ports.
- (B) `IpcConnect` and `IpcBind` take `(name_ptr, name_len)`; `LoadElf` takes `(elf_ptr, elf_len, args_ptr, args_len)`.
- (C) `kernel_box` and `UserMemory::take_boxed` are deleted, so the kernel no longer frees a cell to receive an argument.

This changes the syscall ABI (maintainer-approved). Unchanged: syscall numbers, `system/`, `protocol/*`, the 486SX feature floor. No new `unsafe`; the counts fall.

## Today

`kernel_box` (`usrlib/src/syscall.rs`) allocates a cell through `SyscallNum::Alloc`, writes a `&str` or `&[u8]` into it and passes the cell's address. `KernelUserMemory::take_boxed` reads the fat pointer bitwise and frees the cell with `free_owned`. Three callers: `load_with_args`, `ipc_connect`, `ipc_bind`.

| Port | Number | Arguments | Entry code |
|---|---|---|---|
| x86_32 | `eax` | `ebx`, `ecx`, `edx` | `int80_handler` in `arch/x86/x86_32/src/cpu.rs` |
| x86_64 | `rax` | `rdi`, `rsi`, `rdx` | `arch/x86/x86_64/src/syscall.S` |
| riscv64 | `a7` | `a0`, `a1`, `a2` | `trap_dispatch` in `arch/riscv/riscv64/src/interrupts.rs` |

Measured on `main@1f6812f`:

- 46 `raw_syscall(` call sites: 41 in `usrlib/src/syscall.rs`, 3 in `apps/waitset/src/main.rs`, 1 in `usrlib/src/runtime.rs`, 1 in `usrlib/src/handle.rs`.
- 42 `handle_syscall(` lines in `kernel/src/syscall/mod.rs` (the definition and the tests), and one caller in each port.

Behaviour that user space can see today:

- `Connect`/`Bind` with a zero cell answer `IpcServerNotFound` and never reach the manager.
- A name has no length limit. An empty name in a non-null cell reaches the manager.
- `LoadElf` with a zero cell answers `u64::MAX` in `decode`. An empty image reaches `load_elf` and is rejected as `TooSmall`.
- `LoadElf` checks the argument blob in this order: length limit, null or empty, `validate_arguments_blob`, first argument.

A register probe (a throwaway crate, not committed; `nightly-2026-10-03`) compiled a four-argument inline-asm stub for `rosx-i486-user`, `rosx-user` and `rosx-riscv64-user` with `edi`, `r10` and `a3`. It also showed that `esi` is rejected on x86_32. It also compiled for `mipsel-sony-psx` (`$4`-`$7`), `m68k-unknown-none-elf` (`d1`-`d4`) and ARM (`r0`-`r3`). Compiling proves register usability only; nothing was run.

**Unverified:** what PR #243 finally names its `UserMemory` methods and error type. Settle at M0 by reading the merged `user_memory.rs`.
**Unverified:** whether PR #238 (which adds `ipc_list_services` through `kernel_box`), #240 or #242 merged first. Settle at M0 with `grep -rn "kernel_box\|take_boxed\|raw_syscall(" --include=*.rs .`.

## Design

### Registers

| Port | Fourth argument | Entry change |
|---|---|---|
| x86_32 | `edi` | `push edi` as the fourth cdecl argument before `push edx`; `add esp, 20`. The stub already saves and restores `edi`. |
| x86_64 | `r10` (`syscall` overwrites `rcx`) | `mov r8, r10` before the other moves. `r10` and `r8` are already saved and restored. |
| riscv64 | `a3` | add `const A3: usize = 13` and pass `frame.get(TrapFrame::A3)`. |

One `raw_syscall(num, a1, a2, a3, a4)` per port, not a second four-argument function: a second function is a second `asm!` block and raises the `unsafe` baseline. Call sites with fewer arguments pass `0`.

`handle_syscall(num, a1, a2, a3, a4)` passes `a4` only to the domains that read it (today `process::decode`). The other `decode` functions keep their signatures.

### Name arguments

`Connect { name_ptr, name_len }` and `Bind { name_ptr, name_len }`. The handler copies the name into a `[u8; MAX_SERVICE_NAME_BYTES]` stack buffer with #243's `copy_in` and validates UTF-8 on that copy.

| Input | Answer |
|---|---|
| `name_len == 0` | `IpcServerNotFound`, manager not called |
| `name_len > MAX_SERVICE_NAME_BYTES` | `IpcServerNotFound`, manager not called |
| bad pointer | #243's `UserPointerInvalid` |
| not UTF-8 | #243's `UserTextNotUtf8` |

`MAX_SERVICE_NAME_BYTES = 64` is a kernel-side constant in `kernel/src/syscall/ipc.rs` (`docs/decisions/ipc-service-name-cap.md`). The cap is new behaviour: a fixed buffer needs a bound. If #238 merged first, use its name rules and its `IpcInvalidName` instead, and update the decision record.

### `LoadElf`

`decode`: `elf_ptr == 0` answers `u64::MAX`, as today. The blob checks and their order do not change.

The ELF bytes stay borrowed, not copied: `UserMemory::read_image(at, len) -> Result<&[u8], _>` validates the range (null, overflow) and borrows. It is the one borrow that survives #243, so that a load does not allocate a second copy of the image (`docs/decisions/elf-image-is-borrowed-at-load.md`). The bytes are stable because the caller is parked in the syscall.

### Compatibility

An app built before this plan passes a cell address. Kernel, ROM and disk images must be rebuilt together; there is no ABI version check. An old binary left on a data disk gets an error or a rejected load, not a supported behaviour.

## Milestones

### M0 — pin the behaviour
Read the merged #243 code and settle the **Unverified:** items in `plans/syscall-four-arguments-impl.md`. Add to the kernel unit tests whatever is not yet pinned: the exact name bytes reach `connect`/`bind`; the exact ELF bytes reach `load_elf` (extend the fake host to record them); the blob check order.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass on unchanged production code.

### M1 — carry a fourth argument
The three `usrlib/src/arch/*.rs`, every `raw_syscall` call site (pass `0`), the three entry paths, `handle_syscall` and `process::decode`. Update the register comments in `cpu.rs` and `syscall.S`, `docs/rationale/x86_32-int80-entry.md` and `docs/architecture/syscall-edge.md` in the same commit. No syscall reads `a4` yet, so behaviour does not change.
Gate: `cargo xtask check`; `cargo xtask test` (x86_64); `ROSX_ARCH=x86_32` integration suite; `cargo xtask build riscv64` and the riscv64 integration suite as in `.github/workflows/ci.yml`. Run them through the `xtask-verify` and `qemu-integration-debugging` skills.

### M2 — `Connect` and `Bind` take `(ptr, len)`
`usrlib::Syscall::ipc_connect`/`ipc_bind`, `ipc.rs`, the tests in the Design table (one per row, plus the longest allowed name), and the docs. One commit for both sides of the wire. Convert `ipc_list_services` here too if #238 merged, as `(class_ptr, class_len, buf_ptr, buf_len)`.
Gate: `cargo xtask check`; the three integration runs of M1.

### M3 — `LoadElf` takes four registers; delete the boxes
`load_with_args`, `process.rs`, `read_image`. Delete `kernel_box`, `take_boxed`, its fake counter and its tests, and `docs/todo/retire-take-boxed-kernel-box.md`. Update `syscall-edge.md` (the zero-cell and take-before-checks invariants go away), `docs/rationale/user-memory-access.md` and `docs/rationale/kernel-slab-heap.md`. Lower the `unsafe` baseline as the `record-unsafe-or-baseline-raise` skill says.
The first use of `a4` is here: the integration suites are its proof on each port, because every app launch passes the blob length in it.
Gate: `cargo xtask check`; the three integration runs of M1; `grep -rn "kernel_box\|take_boxed" kernel usrlib apps docs/architecture docs/rationale` prints nothing.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, plus the riscv64 integration suite (`verify` does not cover riscv64). Record the x86_32 kernel and ROM size change against the M0 head.
Gate: both pass on the final head.

## Out of scope

- Pointer validation against page tables, and an ABI version check.
- MIPS, m68k and ARM ports. Each defines its own entry code with the same four-argument contract.
- Removing the other raw borrows; PR #243 owns them.
