# UserMemory fallible copy-in/copy-out — replace raw user borrows with validated copies

> **Status:** planned (2026-12-21). Written against `main@1f6812f`. Nothing in this plan is built yet.
> **Origin:** OS design and architecture review identifying raw user-memory borrows (`&str`, `&[u8]`, `&mut [u8]`, `&Message`) and unchecked UTF-8 in `kernel/src/syscall/user_memory.rs` as soundness and MMU/SMP readiness blockers.
> **Evidence base:** `kernel/src/syscall/user_memory.rs`, `kernel/src/syscall/{process,ipc,port,futures,rom}.rs`, `system/src/error.rs`, `docs/rationale/user-memory-access.md`, `docs/architecture/syscall-edge.md`, `docs/architecture/design-review-checklist.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/syscall-edge.md` first.

## Goal

- (A) Replace the raw borrowing methods on `UserMemory` (`read_str`, `read_bytes`, `read_message`, `write_bytes_mut`, `read_words`, `write_words_mut`) with fallible copy-in / copy-out methods returning `Result<..., UserMemError>`, validating UTF-8 on kernel-owned copies and checking non-null, checked `addr + len` overflow, and typed alignment in `KernelUserMemory`.
- (B) Add two dedicated error codes to `system/src/error.rs`: `UserPointerInvalid = 0x0A01` and `UserTextNotUtf8 = 0x0A02`, keeping `ErrorCode::to_reg`, `ErrorCode::from_code`, and `ALL_ERROR_CODES` in sync (maintainer-approved ABI addition).
- (C) Update `docs/rationale/user-memory-access.md` and `docs/architecture/syscall-edge.md` to match the new contract.

Unchanged: syscall register numbers, `protocol/*`, `usrlib/` ABI (including `take_boxed` / `kernel_box`), the 486SX feature floor, and zero new `unsafe` outside `kernel/src/syscall/user_memory.rs`.

## Today

`kernel/src/syscall/user_memory.rs` confines every user-address dereference in the syscall edge to `KernelUserMemory`, which implements `UserMemory`:

- `read_str(&self, at: UserAddr, len: usize) -> &str` calls `core::str::from_utf8_unchecked` over `core::slice::from_raw_parts`.
- `read_bytes(&self, at: UserAddr, len: usize) -> &[u8]` and `write_bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8]` construct slices directly from raw user addresses.
- `read_words(&self, at: UserAddr, count: usize) -> &[u16]` and `write_words_mut(&self, at: UserAddr, count: usize) -> &mut [u16]` do the same for `u16` slices.
- `read_message(&self, at: UserAddr) -> &Message` borrows a `Message` in place.
- `write_message`, `write_u32`, `write_i32`, `write_wait_event`, and `write_rom_ref` write unconditionally via `core::ptr::write`.
- None of those methods return `Result`, and none check null, overflow, or alignment (only `take_boxed` checks for address zero).

Measured call sites across `kernel/src/syscall/` (15 sites in 5 files, via `rg -n "user\.(read_str|read_bytes|read_message|write_message|write_u32|write_i32|write_bytes_mut|read_words|write_words_mut|take_boxed|write_wait_event|write_rom_ref)" kernel/src/syscall/`):

- `process.rs` (3): `read_str` (L79), `take_boxed` (L93), `read_bytes` (L100).
- `ipc.rs` (5): `take_boxed` (L99, L112), `read_message` (L120), `read_bytes` (L133), `write_bytes_mut` (L140).
- `port.rs` (3): `write_u32` (L88), `write_words_mut` (L102), `read_words` (L110).
- `futures.rs` (3): `write_message` (L125), `write_i32` (L130), `write_wait_event` (L160).
- `rom.rs` (1): `write_rom_ref` (L33).

`take_boxed` has 3 `kernel_box` callers in `usrlib/src/syscall.rs` (L39, L159, L180) and is intentionally kept out of scope here.

`system/src/error.rs` defines error domains `0x01xx`..`0x09xx` with `ALL_ERROR_CODES: [ErrorCode; 43]`.

**Unverified:** exact stack headroom in `process::print` under `TaskStack` watermark checks for a 128 B copy buffer (verify at M2 with `cargo xtask test` on both x86_64 and x86_32).
**Unverified:** exact `ipc::write_data` / `read_data` host signatures in `kernel/src/syscall/hosts.rs` — whether they accept a callback/slice copier or a temporary owned buffer (verify at M0 by inspecting `kernel/src/syscall/hosts.rs` and `kernel/src/ipc/data_manager.rs`).

## Design

- **Error enum (kernel-internal):** `UserMemError` in `kernel/src/syscall/user_memory.rs` with variants `InvalidAddress` (null, overflow, misaligned) and `InvalidUtf8`. Maps to `ErrorCode::UserPointerInvalid` (`0x0A01`) and `ErrorCode::UserTextNotUtf8` (`0x0A02`) at the syscall edge.
- **Validation helper:** One pure helper `validate_range(at: UserAddr, len: usize, align: usize) -> Result<usize, UserMemError>` in `user_memory.rs`:
  - Rejects `len > 0 && at.0 == 0` (null).
  - Rejects `at.0.checked_add(len).is_none()` (overflow).
  - Rejects `len > 0 && at.0 % align != 0` (alignment).
  - Zero-length accesses return `Ok(at.0)` without dereferencing.
- **Fallible copy-based `UserMemory` trait:**
  - `copy_in(&self, at: UserAddr, dst: &mut [u8]) -> Result<(), UserMemError>`
  - `copy_out(&self, at: UserAddr, src: &[u8]) -> Result<(), UserMemError>`
  - `read_message(&self, at: UserAddr) -> Result<Message, UserMemError>`
  - `write_message(&self, at: UserAddr, message: &Message) -> Result<(), UserMemError>`
  - `write_u32(&self, at: UserAddr, value: u32) -> Result<(), UserMemError>`
  - `write_i32(&self, at: UserAddr, value: i32) -> Result<(), UserMemError>`
  - `write_wait_event(&self, at: UserAddr, event: WaitEvent) -> Result<(), UserMemError>`
  - `write_rom_ref(&self, at: UserAddr, view: RomRef) -> Result<(), UserMemError>`
  - `read_words(&self, at: UserAddr, dst: &mut [u16]) -> Result<(), UserMemError>` (or `copy_in` with `align_of::<u16>()` check)
  - `write_words(&self, at: UserAddr, src: &[u16]) -> Result<(), UserMemError>` (or `copy_out` with `align_of::<u16>()` check)
  - `take_boxed<T>(&self, at: UserAddr) -> Option<T>` stays unchanged in this plan.
- **UTF-8 handling for `process::print`:** Copy user bytes in bounded chunks (128 B stack buffer) into kernel memory, validate UTF-8 on the kernel-owned buffer while carrying over any trailing incomplete multi-byte sequence (up to 3 bytes) across chunk boundaries so valid multi-byte code points split across 128 B boundaries print cleanly; return `ErrorCode::UserTextNotUtf8` on invalid UTF-8 and `ErrorCode::UserPointerInvalid` on bad range.
- **Bulk transfers (`process::load_elf`, `ipc::write_data`, `ipc::read_data`):** Copy into/out of kernel-owned buffers without creating `&[u8]` or `&mut [u8]` references to user memory. Keep `unsafe` strictly inside `user_memory.rs` and avoid raising the `unsafe` baseline.
- **Testability:** `FakeUserMemory` implements the same `validate_range` checks against its arena so negative-path unit tests (null, overflow, unaligned, out-of-arena, invalid UTF-8) run on the host without QEMU.

Design principles followed:
- Single authority on validation (`validate_range` inside `KernelUserMemory`).
- No `unsafe` outside `user_memory.rs` (syscall-edge invariant).
- Wire change split into its own commit (design-review checklist §5).
- Zero-dep `no_std` kernel and 486SX floor preserved (`x86_32` uses plain integer checks and byte/word copies).

## Milestones

### M0 — pin the behaviour
Add characterisation tests in `kernel/src/syscall/` pinning current behaviour for `print`, `send_message`, `write_data`, `read_data`, `load_elf`, `port` word I/O, `futures` out-pointers, and `rom` out-pointer on unchanged code. Inspect `kernel/src/syscall/hosts.rs` and `kernel/src/ipc/data_manager.rs` to settle the **Unverified:** host-signature item and record the finding in `plans/user-memory-copy-impl.md`.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass.

### M1 — add error codes to `system/src/error.rs`
In its own commit (checklist §5), add `UserPointerInvalid = 0x0A01` and `UserTextNotUtf8 = 0x0A02` to `ErrorCode` in `system/src/error.rs`, update `from_code`, and update `ALL_ERROR_CODES` (43 -> 45).
Gate: `cargo test -p system` and `cargo xtask check` pass.

### M2 — refactor `UserMemory` and migrate call sites
Implement `UserMemError`, `validate_range`, and the fallible copy-in/copy-out `UserMemory` methods in `kernel/src/syscall/user_memory.rs` (`KernelUserMemory` and `FakeUserMemory`). Update all 12 non-`take_boxed` call sites across `process.rs`, `ipc.rs`, `port.rs`, `futures.rs`, and `rom.rs`, leaving `take_boxed` untouched. Check `unsafe` counts with `cargo xtask check` so no baseline rises.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass.

### M3 — negative-path tests and documentation sync
Add unit tests covering null pointers, `addr + len` overflow, unaligned word/struct pointers, invalid UTF-8, and valid multi-byte UTF-8 split across the 128 B `process::print` chunk boundary. Update `docs/rationale/user-memory-access.md` and `docs/architecture/syscall-edge.md` to document the fallible copy-in/copy-out contract and `UserMemError` mapping.
Gate: `cargo test -p kernel -- --test-threads=1` and `cargo xtask check` pass.

### V — merge evidence
Run `cargo xtask verify` through the `xtask-verify` skill on the final head (covers x86_64 and x86_32 full integration suites and boot-test). Record the results and any x86_32 footprint/latency observations in `plans/user-memory-copy-impl.md`.
Gate: `cargo xtask verify` passes with green logs on both architectures.

## Out of scope

- Retiring `take_boxed` / `kernel_box` from `UserMemory` and `usrlib/src/syscall.rs` — tracked in `docs/todo/retire-take-boxed-kernel-box.md` (separate ABI-change plan).
- MMU page-table range validation, `SMAP`/`SUM` gating, and fault-fixup assembly.
- Changes to `protocol/*` or `usrlib/`.
