# usrlib IPC API — one typed, safe way to use kernel IPC

> **Status:** planned (2026-12-22). Written against `main@61e4363`. Nothing in this plan is built yet. **Execute only after `plans/ipc-bug-fixes.md` (PR #248) is built and merged.**
> **Origin:** design discussion with the maintainer: apps and protocol crates call IPC syscalls directly and repeat the same token, retry, drain, held-data and waitset code.
> **Evidence base:** `usrlib/src/{ipc,syscall,handle,input}.rs`, `protocol/*/src/*client.rs`, `apps/*/src/main.rs`, `apps/shell/src/{launcher,shell}.rs`, `kernel/src/ipc/{ipc_manager,mailbox_manager,data_manager}.rs`, `docs/architecture/ipc-and-futures.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/ipc-and-futures.md` first.

## Goal

- (A) Clients use `Connection` and `Channel`, servers use `Service` and `EventSource`, and nobody outside `usrlib` handles a connection, binding, future or data handle.
- (B) The API is idiomatic: ownership releases resources, misuse across tasks or modes does not compile, errors compose with `?`.
- (C) Migration runs from simple to complex: basic clients, basic servers, then the multiplexing programs, with `ipd` and `tcpd` last.

Unchanged: the syscall ABI, `system/`, every `wire.rs`, the kernel, the 486 floor. No new `unsafe`. Approving this plan approves edits to the client code in `protocol/*`, not to any wire format.

## Today

- Names are `class/instance`. A client connects by class (`ipc_connect_class`) or by path (`Syscall::ipc_connect`). A server binds with `bind_instance(class, stem, Syscall::ipc_bind)` (`usrlib/src/ipc.rs`).
- A request and reply is `ipc_send`, `ipc_receive_message`, `wait_for_message` and a `connection()` check, copied into each protocol client.
- The data token is obtained by formatting a handle as hex and parsing it back (`data_token`, `conn_token`, `handle_token`), although `value()` returns it.
- Each client and daemon has its own chunked `ipc_data_read` loop.
- Daemons keep a `Vec<(owner, UserDataHandle)>` of reply objects and release it on that owner's next request. `ne2kd`, `ipd` and `tcpd` also bound it at 32 per owner for pushes or data.
- Two call sites break ownership on purpose: the `random` command sends on a disconnected handle and prints `RANDOM Stale rejected` (`tests-integration/tests/ipc_random.rs`), and `ping burst` sends without receiving (`ipc_wake_latency.rs`).
- Kernel pipes added three users: `usrlib/src/stdio.rs` (one `kpiped` connection cached in a static, behind a private `Transport` trait), pipe creation and close in `apps/shell/src/launcher.rs`, and `apps/bench/src/pipe_path.rs`.
- Multiplexing programs (`uartd`, `ne2kd`, `ipd`, `tcpd`, the shell, `TcpStream::read_timeout`) build a waitset by hand.

Kernel behaviour the design depends on, from reading the code:

- A mailbox delivers to the oldest parked receive.
- The send direction is chosen by whether the caller is the connecting task.
- Disconnect frees the connection's data objects. Today only the writer can release one; after PR #248 a task that may read an object may also release it.
- When a server's group dies its names are unbound and sends fail, but a client receive already parked stays parked. **Unverified:** settle at M0 with a `kernel` unit test that parks a receive, calls `unbind_group` and inspects the future.

## Design

Module `usrlib::ipc`, split into `ipc/{mod,transport,connection,channel,service,data,select}.rs`. Each item lands in the milestone that gives it its first production caller; an item with no caller is not added.

```rust
pub type Frame = [u8; MESSAGE_PAYLOAD_BYTES];
pub enum Retry { Attempts(u32), Forever }          // 100 ms apart
pub enum IpcError { ServiceNotFound, Refused, AlreadyBound, InvalidName,
                    Disconnected, Congested, Data(DataError) }   // Display + core::error::Error

impl Connection {                                   // every incoming message answers a request
    pub fn connect(class: &str) -> Result<Self, IpcError>;              // one attempt
    pub fn connect_with(class: &str, retry: Retry) -> Result<Self, IpcError>;
    pub fn connect_path(path: &str) -> Result<Self, IpcError>;
    pub fn connect_path_with(path: &str, retry: Retry) -> Result<Self, IpcError>;
    pub fn call(&self, request: &Frame) -> Result<Message, IpcError>;
    pub fn notify(&self, frame: &Frame) -> Result<(), IpcError>;        // no answer expected
    pub fn attach(&self, payload: &[u8]) -> Result<DataObject<'_>, IpcError>;
    pub fn subscribe(self, request: &Frame) -> Result<(Channel, Message), IpcError>;
    pub fn into_channel(self) -> Channel;
}

impl Channel {                                      // messages arrive on their own, or later
    pub fn send(&self, frame: &Frame) -> Result<(), IpcError>;
    pub fn send_holding(&self, frame: &Frame, object: DataObject<'_>) -> Result<(), IpcError>;
    pub fn receive(&self) -> Result<Message, IpcError>;
    pub fn try_receive(&self) -> Result<Option<Message>, IpcError>;
    pub fn receive_timeout(&self, limit: Duration) -> Result<Option<Message>, IpcError>;
    pub fn attach(&self, payload: &[u8]) -> Result<DataObject<'_>, IpcError>;
}

impl DataObject<'_> { pub fn token(&self) -> u32; }                     // Drop releases
impl Message { pub fn data(&self) -> &Frame; }
pub fn read_data(token: u32) -> Result<Vec<u8>, IpcError>;          // releases after the last chunk

impl Service {
    pub fn bind(class: &str, stem: &str) -> Result<Self, IpcError>;     // wraps bind_instance
    pub fn bind_with(class: &str, stem: &str, retry: Retry) -> Result<Self, IpcError>;
    pub fn receive(&self) -> Result<Request<'_>, IpcError>;
    pub fn serve(&self, handler: impl FnMut(Request<'_>)) -> !;
    pub fn attach(&self, peer: Peer, payload: &[u8]) -> Result<DataObject<'_>, IpcError>;
    pub fn push_holding(&self, peer: Peer, frame: &Frame, object: DataObject<'_>) -> Result<(), IpcError>;
}

impl Request<'_> {
    pub fn peer(&self) -> Peer;
    pub fn data(&self) -> &Frame;
    pub fn attach(&self, payload: &[u8]) -> Result<DataObject<'_>, IpcError>;
    pub fn reply(self, frame: &Frame) -> Result<(), IpcError>;
    pub fn reply_holding(self, frame: &Frame, object: DataObject<'_>) -> Result<(), IpcError>;
}

impl Peer { pub fn id(self) -> u32; pub fn send(self, frame: &Frame) -> Result<(), IpcError>; }

impl EventSource {                                  // kernel events only (IRQ, scancodes)
    pub fn bind(path: &str) -> Result<Self, IpcError>;
    pub fn receive(&self) -> Result<Frame, IpcError>;
}

impl Selector {
    pub fn new() -> Result<Self, IpcError>;
    pub fn add_receive(&mut self, source: &impl Waitable, tag: u32) -> Result<(), IpcError>;
    pub fn add_future(&mut self, future: UserFutureHandle, tag: u32) -> Result<(), IpcError>;
    pub fn add_timer(&mut self, after: Duration, tag: u32) -> Result<(), IpcError>;
    pub fn wait(&mut self) -> Result<u32, IpcError>;
}
```

### Rules

- **Ownership.** `Drop` on `Connection` or `Channel` cancels or consumes a waiting receive, then disconnects. `Drop` on `Selector` releases the waitset and cancels its timers. `Service` has no `Drop`: there is no unbind syscall.
- **Threads.** `Connection`, `Channel`, `Service` and `EventSource` are neither `Send` nor `Sync` (`PhantomData<*const ()>`, no `unsafe`). `Peer` is both: any non-client task sends towards the client.
- **`&self` everywhere.** State lives in `Cell` and `RefCell`, so several open files can share one `Connection`.
- **One waiting receive.** Each `Channel`, `Service` and `EventSource` owns at most one. A timed-out or unselected receive stays and is reported by the next wait. `Waitable` is sealed.
- **Mode switch is one way.** `Connection` becomes `Channel` by value. A protocol wrapper that subscribes must consume itself (`Ne2k::watch(self) -> NicLink`), so later request/reply calls do not compile.
- **Held data.** `reply_holding` keeps an object until that peer's next request. `push_holding` and `send_holding` keep the last 32 per peer and never release on a request. `tcpd` uses `push_holding` for data, because a request from the client does not prove the data was read (bug B1b). A send that answers `Disconnected` drops that peer's objects.
- **Frames, not generic codecs.** Some replies borrow from the frame, so typed decoding stays in the protocol crates.
- **Connect is one attempt by default.** Call sites that retry today pass `Retry` and keep their current count.
- **Pipes.** `usrlib::stdio` is inside `usrlib` and needs a connection in a static, which `Connection` cannot be. It keeps its own calls. Sharing that connection between tasks may be a bug: M0 settles it.
- **Transport seam.** `Connection<T: Transport = KernelTransport>` and the other types likewise. Reason for a one-implementation trait: unit tests script message order without QEMU. `Transport` covers only the calls these types make.
- **Errors.** Protocol `ClientError`s add `From<IpcError>`. Each client keeps the error variants its callers can observe today.

### Defaults to confirm in review

`serve` and `receive` both exist; `EventSource` is separate from `Service`; the hold limit is a fixed 32; `Selector` is rebuilt per loop turn, so the source added first wins when several are ready.

## Milestones

Old and new APIs coexist until M10. Each step removes an old helper with its last caller and leaves `cargo xtask check` green. No step changes a `wire.rs`.

### M0 — pin the behaviour

Confirm the bug plan has merged and re-read the files it changed: the release rule, the `TcpStream` read state (B1), `input.rs` (B2) and the `ip` client's payload hand-off (A2). The migration keeps each of those behaviours and `ipc_bugs.rs` stays green.

Check the suspected pipe bug, which has the shape of B2. `usrlib/src/stdio.rs` caches `STDIN_CONNECTION` and `STDOUT_CONNECTION` in process-wide statics, and the send direction depends on whether the caller is the connecting task. So a second task that prints into a pipe may send into its own mailbox. **Unverified:** settle by running a program with piped output where the main task prints first and a spawned task prints next. If PR #248 fixed it, record the fix and its test in the evidence log. If not, report it on PR #248 (or to the maintainer if #248 is closed) and do not start M1 until the maintainer says where it is fixed. Settle each **Unverified:** claim. List the integration case that covers each program migrated below, and add a characterisation case where there is none (**Unverified:** `threads`, `echo`, `uartd` on riscv64; settle with `ls tests-integration/tests`). Record the size of each migrated binary as the baseline.
Gate: `cargo xtask verify` green on the unchanged code.

### Phase 1 — basic clients

**M1 — foundation and the plain request/reply clients.** `Transport`, `IpcError`, `Retry`, `Message`, `Connection::{connect*, call}`. Migrate `apps/mem`, `apps/ps` and the `random` command in `apps/shell/src/shell.rs`. Its stale-handle probe cannot be written with an owning type: it stays on `Syscall` until M10. Unit tests: retry counts, error mapping, drop disconnects, each against a fake `Transport`. Compile-fail check that `Connection` is not `Send` (see `docs/decisions/compile-fail-probes-inside-cargo-test.md`).
Gate: `cargo test -p usrlib`; integration `ps_listing`, `kstats_mem`, `ipc_random`.

**M2 — data and the request/reply protocol clients.** `attach`, `DataObject`, `read_data`. Migrate the `pci`, `ata`, `block`, `block::manager` and `vfs` clients, the `ping` rounds (not `burst`) and `apps/bulk`. `VfsFile` borrows its `Vfs`. Delete their `data_token` and drain loops. `init` holds one `Vfs` across plan steps only if the borrow change requires it; otherwise leave it.
Gate: protocol crate tests; integration `ipc_ping`, `ipc_bulk`, `ipc_vfs`, `vfs_hdd_flow`, `ata_read`, `ata_write`, `disk_boot`.

### Phase 2 — basic servers

**M3 — `Service` and `Request`.** Migrate `randomd`, `echo`, `pong`. `serve` sleeps before retrying a failed receive; today's loops spin. `pong` then holds one reply per peer, not one in total.
Gate: integration `ipc_ping`, `ipc_bulk`, `ipc_random`.

**M4 — servers that hold reply data.** `reply_holding`, release-on-next-request. Migrate `pcid`, `blockd`, `atad`, `vfsd`. Delete their `held` vectors and token helpers. Unit tests: release happens on the same peer's next request and not on another's.
Gate: integration `ipc_vfs`, `vfs_hdd_flow`, `partitioned_hdd_flow`, `fat_partition_flow`, `blockd_refresh_witness`.

**M5 — deferred replies and events.** `Peer`, `EventSource`, `Connection::notify`. Migrate `inputd`, `ps2d` and `usrlib/src/input.rs`. `input.rs` keeps connecting per call, as the bug plan leaves it.
Gate: integration `ctrl_c`, `ted_edit`, `shell_single_shots`.

### Phase 3 — more than one source

**M6 — `Channel` and `Selector`.** Migrate `TcpStream` (`read_timeout` becomes `receive_timeout`, replies are matched by type), the shell's `ControlWatcher`, `apps/init` service probing, `ping burst` (`send_holding`), the launcher's pipe creation, `apps/bench/src/pipe_path.rs` and `apps/threads`. `apps/threads` keeps its existing `unsafe` dereference to demonstrate cross-task misrouting.
Gate: unit tests for timeout-keeps-the-receive and push-before-reply; integration `tcp_slirp`, `ctrl_c`, `shell_background`, `waitset_timer_order`, `ipc_wake_latency` and the shell pipeline cases.

**M7 — drivers that multiplex.** Migrate `uartd` and `ne2kd` to `Service`, `EventSource`, `Selector` and `push_holding`.
Gate: integration `ne2k_smoke`, `ne2k_watch`, `arp_watch`; riscv64 boots to the shell and accepts input.

### Phase 4 — proxies

**M8 — `ipd`.** `Ne2k::watch(self) -> NicLink` with `transmit` and `next_event`; the `ip` client's subscribing side becomes a `Channel` wrapper; `ipd` uses `Service`, `NicLink` and `Selector`. `arp`, `ne2k` and `ip` CLI apps follow the changed client types.
Gate: integration `ip_slirp`, `ip_inject`, `ip_arp_retry`, `arp_slirp`.

**M9 — `tcpd`.** `Service` with `push_holding` for data, the `ip` wrapper as its second source, `Selector` for its timers.
Gate: integration `tcp_slirp`.

### Phase 5 — close the door

**M10 — remove the old surface.** Make the IPC functions of `Syscall` and the binding, connection and data handle types crate-private; move `apps/ipcprobe` to the new API, or to `raw` where it provokes a misuse; delete `ipc_send_value`, `ipc_receive_value`, `send_data`, `receive_data` and `ipc_connect_class` if unused. `apps/waitset` sends invalid calls and the `random` command probes a stale handle, both on purpose: give them the smallest opt-in (`usrlib` feature `raw`). Update `docs/architecture/ipc-and-futures.md`.
Gate: `grep -rn 'Syscall::ipc_' apps protocol` matches only `apps/waitset` and the stale probe.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head. Report binary size per migrated app against M0, for x86_64 and x86_32.

Each phase is a sensible PR boundary.

## Risks and coordination

- **PR #248 (bug fixes)** must merge first. Its probe app `apps/ipcprobe` adds one more IPC user.
- **PRs #243 and #244** change `usrlib/src/syscall.rs` beneath `connect` and `bind`. `KernelTransport` is the only new caller, so rebase there.
- **Selector order.** A client flooding a daemon can starve a later source, as the hand-written loops can today.
- **`ipd` transmit.** `send_holding` keeps up to 32 frames instead of releasing one per acknowledgement, at most about 48 KiB of the 256 KiB budget.

## Out of scope

Each gets a `docs/todo/` file in the milestone that first meets it:

- Waking a parked receive when its server dies (kernel).
- A persistent, fair `Selector`.
- `call` with a time limit (no caller).
- Typed wrappers for tasks, processes, time and devices; the non-IPC syscalls.
