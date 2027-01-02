# UserMemory: every user-pointer dereference of the syscall edge in one adapter

## Why this is hard
RosX has no MMU separation between user and kernel: a register from a syscall is a plain
kernel address. Each syscall arm used to carry its own raw `from_raw_parts` / `ptr::write`, so
the same trust was restated a dozen times and no unit test could reach the code. The seam moves
typed raw user accesses into `kernel/src/syscall/user_memory.rs`, validates them there, and hands
out copies: `validate_range` refuses null, a length above `isize::MAX`, `addr + len` overflow
and a misaligned address before any copy happens, `process::print` checks UTF-8 on a kernel-owned chunk buffer, and the
one borrow that crosses the adapter is the `LoadElf` image, stable while the caller is parked
in the syscall. `Dealloc` remains an unchecked exception tracked in
`docs/todo/dealloc-syscall-kernel-address.md`.

## Invariants relied on
- Every user access goes through `validate_range`: a non-zero length refuses address zero, a
  length above `isize::MAX`, a range that overflows `usize`, and an address not aligned to the
  accessed type. A zero-length access answers `Ok` without dereferencing.
- The handler works on copies. `copy_in` / `copy_out` move bytes, and the typed methods
  (`read_message`, `write_message`, `write_u32`, `write_i32`, `write_wait_event`,
  `write_rom_ref`, `write_io_grant`, `read_words`, `write_words`) validate first, then copy one
  value or slice. The one exception is `read_image`, which borrows the `LoadElf` image after the
  same validation and hands it to the loader, which copies segments into program memory once
  (`docs/decisions/elf-image-is-borrowed-at-load.md`).
- `UserMemError` never crosses the edge: `to_reg` answers it as
  `ErrorCode::UserPointerInvalid` (`0x0A01`) for `InvalidAddress`.
- `process::print` asks the adapter to validate the whole text span (`UserMemory::validate_span`) before the first chunk copy, then copies user
  bytes in bounded 128-byte chunks and validates UTF-8 on the kernel-owned buffer. A valid code
  point split across a chunk boundary prints cleanly (an incomplete trailing sequence of at most
  3 bytes is carried into the next chunk). Invalid UTF-8 never fails the call and never drops
  bytes: each invalid sequence — including one truncated at the end of the input — prints one
  `U+FFFD` replacement character in its place. `Print` is stateless, so a code point split
  across two calls cannot be rejoined: each fragment carries its own replacement character;
  only the pipe path is byte-exact (`docs/architecture/pipes.md`).
- The variable-size arguments cross as `(ptr, len)` register pairs and nothing else: names are
  copied into bounded kernel stack buffers, and the ELF image is the validated borrow above.
  No user-held pointer to a kernel-heap cell crosses the edge — the old boxed-cell wire was
  retired by `plans/syscall-four-arguments.md`. `Dealloc` is the remaining exception: its
  register pointer reaches `KernelMemoryHost::dealloc_owned` without `UserMemory` validation.
  M0 tracks the live-kernel-block risk in `docs/todo/dealloc-syscall-kernel-address.md`; M3
  must add a checked release route before claiming every syscall pointer is checked.

## What breaks if changed
Dereferencing a user address outside the adapter re-splits the validation and the syscall
files stop being testable without real user memory. `Dealloc` is the current counterexample;
M3 must put its release behind a checked route. Handing out a borrow of user memory
re-introduces the aliasing risk the copy semantics retired — the one exception is the
`LoadElf` image, borrowed after validation while the caller is parked in the syscall. A new
typed method must carry its `validate_range` call — the helper is the single validation
authority.

## Evidence
`kernel/src/syscall/mod.rs` tests drive every non-blocking arm with host-valid addresses;
the integration suites (shell, IPC, ELF launch, ports/ATA) exercise the blocking and
pointer-heavy arms on both arches.

## Status
verified
