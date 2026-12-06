# UserMemory: every user-pointer dereference of the syscall edge in one adapter

## Why this hard
RosX has no MMU separation between user and kernel: a register from a syscall is a plain
kernel address. Today the kernel trusts it — no validation of range, null, alignment or
content. Each syscall arm used to carry its own raw `from_raw_parts` / `ptr::write`, so the
same trust was restated a dozen times and no unit test could reach the code. The seam keeps
the trust (validation would be a behaviour change, out of scope) and moves every raw user
access into `kernel/src/syscall/user_memory.rs`.

## Invariants relied on
- The caller task is parked inside its own syscall for the whole call, so the bytes behind
  a register cannot change or disappear while the handler borrows them.
- User space passes addresses of memory it allocated through `Alloc`/its own stack, and
  honors the width for word slices (`read_words` / `write_words_mut`). Nothing checks this;
  exactly as before the seam.
- A handler borrows from `UserMemory` at most once at a time and drops the borrow before
  the next borrow or the manager call that consumes it. `write_bytes_mut` hands out
  `&mut [u8]` from `&self`; overlapping borrows would be an aliasing violation.
  `read_message` hands out `&Message` for exactly one manager call — the same borrow
  discipline as a slice, and no copy of the envelope on the send path.
- `take_boxed` reads the value out of usrlib's `kernel_box` cell and frees the cell with
  the `ForGroupMemory` port's `free_owned`; the freed cell is the box, not the bytes it points at.
  A cell at address zero is reported through `report_null_free`, never read, and answered
  with the caller's `if_zero` fallback. The fallback reaches a host call only where the host
  itself rejects that value (`LoadElf`: `inspect(&[])` is `TooSmall`); `Connect` and `Bind`
  answer a zero name cell with `IpcServerNotFound` before the read, because `bind_service("")`
  would otherwise register the empty name as a real service.

## What breaks if changed
Dereferencing a user address outside the adapter re-splits the trust and the syscall files
stop being testable without real user memory. Dropping a borrow discipline the adapter
promises (bullet 3) is UB the compiler cannot see. Validating a pointer here changes
behaviour user space can observe and needs its own plan.

## Evidence
`kernel/src/syscall/mod.rs` tests drive every non-blocking arm with host-valid addresses;
the integration suites (shell, IPC, ELF launch, ports/ATA) exercise the blocking and
pointer-heavy arms on both arches.

## Status
verified
