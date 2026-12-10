# The syscall edge

## Invariants

- `handle_syscall` only routes: it matches the syscall number to a domain and calls that domain's `decode` and `handle`. It holds no handler logic.
- `decode` is pure: it turns registers into a typed domain request, or answers a `Reply(usize)` for the rejections the registers alone decide (bad packed handle, malformed `Layout`, out-of-range exit code, null boxed-ELF cell). It never calls the kernel.
- Only `user_memory.rs` and the `KernelMemoryHost` allocator calls in `hosts.rs` contain `unsafe`. The `UserMemory` adapter holds every user-address dereference; the production host structs in `hosts.rs` hold every call to the kernel context (`kernel::<P>()`) and `services()`, with one exception: `UserMemory::take_boxed` frees the cell it reads, exactly as `take_kernel_box` did. The two allocator blocks in `KernelMemoryHost` are not user dereferences: their pointer and layout never come from a register read of user memory — `alloc` hands out a fresh kernel block and `dealloc` returns one the allocator itself handed out.
- A host trait names what its domain needs from the kernel, nothing more; the caller task and the caller's loaded-image group resolve inside the production host, never in a request.
- A future reports its own result through `Future::report`; the syscall edge never downcasts a future to learn what it carries.
- The order an old arm fixed stays fixed: authorization answers before a null out-pointer (`PortIn`), the boxed name or ELF cell is taken before the manager or the blob checks run (rejected calls still free the cell), and `Exit` diverges.

## Design

`kernel/src/syscall/` — the user/kernel boundary is a thin, testable seam. One file per domain (`futures`, `ipc`, `memory`, `port` — which also carries `Irq*` —, `process`, `rom`) holds three parts: a `Request` enum with typed fields (`FutureHandle`, `IpcConnectionHandle`, `Layout`, `UserAddr`), a pure `decode(num, a1, a2, a3) -> Decoded`, and `handle(host, user_memory, request) -> usize`. Dispatch is generic, not `dyn`: the syscall path runs with IF=0 and static dispatch costs nothing on a 486.

`user_memory.rs` — the one adapter that dereferences a user address (`KernelUserMemory`), with the rationale in `docs/rationale/user-memory-access.md`. `take_boxed` owns the read-and-free pair for `take_kernel_box`'s old cells, and with it the single zero-cell rule and the single report: a cell at address zero is reported through the `BAD-FREE` counter, never read, and returns `None`; each caller answers the `None` — `Connect` and `Bind` return `IpcServerNotFound` before the manager (`bind_service("")` would register the empty name as a real service), `LoadElf` proceeds with the empty image `inspect` rejects as `TooSmall`. `hosts.rs` — one production host per domain (`KernelFuturesHost<P>` and so on), each forwarding to `kernel::<P>()` and `services()`; `handle_syscall::<P>` and the hosts are instantiated with the arch `Platform`, so the syscall route carries no `dyn`. The same file owns `current_group_owner()`: the caller's group or `FutureOwner::Kernel` is decided in one place, and the ELF-rejection log line is printed by `KernelProcessHost::load_elf` because only the kernel edge may print.

Each domain is unit-testable with a fake host and `FakeUserMemory` (real addresses into plain locals); `kernel.rs`'s test stub carries a `StubPortIo`, so the port grant paths reach unit tests too.
