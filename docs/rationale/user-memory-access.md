# UserMemory: every user-pointer dereference of the syscall edge in one adapter

## Why this is hard
RosX has no MMU separation between user and kernel: a register from a syscall is a plain
kernel address. Each syscall arm used to carry its own raw `from_raw_parts` / `ptr::write`, so
the same trust was restated a dozen times and no unit test could reach the code. The seam moves
every raw user access into `kernel/src/syscall/user_memory.rs`, validates it there, and hands
out copies: `validate_range` refuses null, `addr + len` overflow and a misaligned address
before any copy happens, `process::print` checks UTF-8 on a kernel-owned chunk buffer, and no
borrow of user memory crosses the adapter.

## Invariants relied on
- Every user access goes through `validate_range`: a non-zero length refuses address zero, a
  range that overflows `usize`, and an address not aligned to the accessed type. A zero-length
  access answers `Ok` without dereferencing.
- The handler works on copies. `copy_in` / `copy_out` move bytes, and the typed methods
  (`read_message`, `write_message`, `write_u32`, `write_i32`, `write_wait_event`,
  `write_rom_ref`, `write_io_grant`, `read_words`, `write_words`) validate first, then copy one
  value or slice. No `&[u8]`, `&mut [u8]` or `&Message` pointing into user memory leaves the
  adapter.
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
- `take_boxed` is the one unvalidated path left, out of scope until MMU isolation: it reads
  the value out of usrlib's `kernel_box` cell and frees the cell with the `ForGroupMemory`
  port's `free_owned`; the freed cell is the box, not the bytes it points at. A cell at
  address zero is reported through `report_null_free`, never read, and returns `None` — one
  zero-cell rule and one report in the adapter; each caller answers the `None` itself:
  `Connect` and `Bind` return `IpcServerNotFound` before touching the manager (a real
  `bind_service("")` would register the empty name as a service), `LoadElf` proceeds with an
  empty image and `inspect` answers `TooSmall`.

## What breaks if changed
Dereferencing a user address outside the adapter re-splits the validation and the syscall
files stop being testable without real user memory. Handing out a borrow of user memory
re-introduces the aliasing risk the copy semantics retired. A new typed method must carry its
`validate_range` call — the helper is the single validation authority.

## Evidence
`kernel/src/syscall/mod.rs` tests drive every non-blocking arm with host-valid addresses;
the integration suites (shell, IPC, ELF launch, ports/ATA) exercise the blocking and
pointer-heavy arms on both arches.

## Status
verified
