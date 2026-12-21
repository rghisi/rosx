# Pipes

## Invariants

- The wire contract for pipes lives only in `system::pipe`: ops `Create`/`Write`/`WriteBulk`/`Read`/`Close` (tags 1–5), replies `Created`/`Wrote`/`Data`/`DataBulk`/`Eof`/`Error` (tags 16–22), `PipeId(u32)` with the slot in the low 8 bits and the generation in bits 8..24, and the stdio marker codec (`encode_marker`/`parse_marker`, byte `0x01` prefix). Numbers and layouts only; no mechanism.
- `kpiped` runs as a kernel function task (`[K] Kpiped`, scheduled beside `[K] Kstatsd` on every arch) mirroring the `kstatsd` pattern: `main()` binds `"KPIPED"` and loops `serve_one<H: KpipedHost>`; the zero-sized `KernelKpipedHost` holds every `kernel()`/`services()` call; the `PipeTable` is a local in `main` — no shared static, no `IrqCell`.
- The core is pure and host-free: `PipeTable::apply(conn, request, bulk) -> Vec<Outgoing>`. All parking and waking lives inside the table; the host only sends, reads and writes IPC data objects.
- One parked read and one parked write per pipe; a second one answers `Busy`. `Write` accepts `min(len, room)` and answers `Wrote(count)`; the client loops over the remainder. `WriteBulk` is the same after the service reads the client's data object into memory.
- `Read` answers `Data` (≤ 58 bytes inline), a `DataBulk` object when more is available than fits inline, parks while the ring is empty and the writer is open, and answers `Eof` when the ring is empty and the writer is closed. A write that lands data wakes a parked read.
- `Close` is fire-and-forget and idempotent. Closing the writer wakes a parked read with the remaining data or `Eof`; closing the reader answers `BrokenPipe` to a parked write and to every later write. When both ends are closed the slot is freed and its generation bumps, so a stale or recycled id answers `NoSuchPipe`.
- A reply whose send fails with `ConnectionNotFound` is the only death notice the kernel gives: the service reports it back and the table closes that end. Congestion is not death.
- `RING_BYTES` (4096) per pipe is allocated at `Create` and freed with the slot, so idle memory is zero; `Create` on a full table (`MAX_PIPES` = 16) answers `TableFull`.
- The service releases its own `DataBulk` reply objects (at most one outstanding per reader connection, released when the next bulk reply goes to that connection); it never releases a client-written object — release is writer-only, so the client releases its own `WriteBulk` object after the `Wrote` reply. Task and connection death reclaim through the IPC data family's gc.
- The reader consumes a `DataBulk` object before sending its next request on the same connection; the service relies on that ordering when it releases the previous object.

## Design

`kpiped` is the second kernel-hosted IPC service, after `kstatsd` (see `kstatsd-and-rom.md`), and follows the same seam: one turn of `serve_one` per request, generic over the `KpipedHost` trait so a fake host drives every branch in unit tests, with the real `kernel()`/`services()` calls confined to `KernelKpipedHost`.

Each pipe is one slot of `MAX_PIPES` holding a `RING_BYTES` ring buffer, the two end connections (bound lazily by the first `Read`/`Write` on that end), the open flags of both ends, and at most one parked read and one parked write. `Create` allocates the ring and answers `Created` with a fresh `PipeId`; the slot's generation bumps every time the slot is recycled, which is what makes a stale id fail closed with `NoSuchPipe` instead of reaching a stranger's pipe.

Backpressure is the whole point of the design. A writer that finds no room parks its bytes (the connection stays, the bytes stay) and is answered when a read frees space — with whatever then fits, because the client loops over its remainder. A reader that finds an empty ring parks and is woken by the next write that lands data, or by the writer's `Close` (remaining data, or `Eof` when the ring drained). A reader that finds the writer gone is told `Eof` immediately. A writer whose reader is gone is told `BrokenPipe` — once, at the parked write, and for every later write. When both ends close, the slot frees and the ring goes with it, so an idle table costs nothing.

Large reads ride the IPC data family like the kstats process table: the reply carries a `DataBulk` token and the bytes ride a data object on the reader's connection. Release is writer-only (pinned by the M0 tests in `kernel/src/ipc/`), so the service — the writer of its own `DataBulk` objects — releases the previous object on a connection when the next one goes out, and the client, the writer of its own `WriteBulk` objects, releases after the `Wrote` reply. Death of either task or connection reclaims through the data family's gc.

Peer death has exactly one kernel-side signal: a send that fails with `ConnectionNotFound`. When that happens the service tells the table, which closes the dead end as if it had sent `Close` — waking whatever was parked on it — and the pipeline's other end learns through the normal `BrokenPipe`/`Eof` answers. The shell's backstop (plan `kernel-pipes.md`, D5) covers peers that die without the service ever having something to say to them.

The stdio marker codec lives in `system::pipe` because the shell and `usrlib` must agree on it byte for byte: one argument starting with `0x01`, then `stdio=` and up to two `in:<hex>`/`out:<hex>` pipe-id fields separated by `,`. A malformed marker is never stripped and never honoured.
