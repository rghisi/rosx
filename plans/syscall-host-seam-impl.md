# Syscall host seam — implementation evidence log

Parent document: `plans/syscall-host-seam.md`. Base: `main@08ff6c7`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

Host: Linux x86_64, 4 cores. Toolchain: nightly per `rust-toolchain.toml` (`rustc 1.101.0-nightly (0abfedbc7 2026-10-02)`).

## Decisions taken

- M0 keeps `#[cfg(not(test))]` on the five arms that read `Kernel::port_io`/`port_pool` (the spike's only compile blockers) and adds a `#[cfg(test)] Ok(_) => 0` arm so the match stays exhaustive without them. The M3 `port` commit removes these last walls. Reason: the plan commits only what passes the gate, and moving the fields is the port domain's own step.
- `install_stub_kernel` in `kernel.rs`'s `#[cfg(test)]` module became `pub(crate)` so the syscall tests can drive `handle_syscall` through the same stub kernel the kernel tests use. Test scaffolding stays under `cfg(test)`.
- M1: `FutureReport` is `pub`, not the plan's `pub(crate)` — a method of the `pub trait Future` cannot name a `pub(crate)` type (private-in-public). It stays kernel-internal: `kernel` is used only by the two `arch` crates and the enum touches no wire.
- M2: the plan's literal "one `unsafe` block per method" would raise the crate `unsafe` count (12 adapter methods + the fake's blocks), against the "fall or hold" rule. Shape chosen instead: `KernelUserMemory` keeps six tiny `unsafe` primitives (`peek`, `poke`, `bytes`, `bytes_mut`, `words`, `words_mut`) plus the `take_boxed` free and the unchecked `read_str` — eight items, each with its 6-line `///` linking `docs/rationale/user-memory-access.md` — and every trait method is a safe forwarder. Handlers keep zero `unsafe`. The fake forwards to the adapter and adds a counter: zero `unsafe` of its own. All user-pointer dereference still lives only in the adapter.

## Milestones

### M0 — what blocks the syscall file under test

Spike: deleted all 21 `#[cfg(not(test))]` attributes from `syscall.rs` and ran `cargo test -p kernel --lib --no-run`. Result: exactly five compile errors, all E0609 — four reads of `kernel().port_io` (`PortIn`, `PortOut`, `PortInBlock`, `PortOutBlock`) and one of `kernel().port_pool` (`PortAcquire`). Nothing else blocks: `print`, `kprintln!`, `services()`, `platform::interrupt`, `crate::rom`, the task helpers and `take_kernel_box` all compile under `cfg(test)`.

Why `port_io`/`port_pool` are `cfg(not(test))` (the plan's unverified claim): a chain of two commits, neither a design choice. `83b068d` wrapped the syscall file in `cfg(not(test))` "to fix pre-existing test compilation issues" (its message). Long after, `78f65ed` (#137, the zero-warning policy) gated the two `Kernel` fields because their only reader was the already-gated syscall file, so they were dead fields under `cfg(test)`. The gating is circular bookkeeping, not a constraint: the fields are plain `&'static` trait-object/slice references and accept any stub; the concrete `PortIo` implementation lives in `arch/x86-generic`, outside the kernel crate. The M3 `port` commit gives the port domain a host, which breaks the circle and lets the fields lose their gating.

Characterisation tests: 20 tests in `kernel/src/syscall.rs`'s new `#[cfg(test)] mod tests`, calling the real `handle_syscall` through the stub kernel. They pin: unknown number → `0`; `Now` → the cpu clock; `Alloc`/`Dealloc` round trip through group-byte accounting; malformed layouts → `0`; `IsFutureCompleted` for untokenized/absent/live/completed handles (absent reads completed — `unwrap_or(true)`); `WaitFuture` untokenized → `0`, on a waitset → `WaitsetLeafRequired`, of a completed plain future → `0`; `WaitsetCreate`/`Attach`/`Detach`/`Drop` happy paths and every error mapping, including the trap that `Attach` judges the child before the parent and forbids waitset nesting; `Kill` untokenized/absent → `TaskKillTargetTerminated`; `LoadElf` with a null ELF cell → `u64::MAX as usize`. Arms that block, diverge or print (`Sleep`, `Spawn`, `Yield`, `Exit`, `Print`, `WaitsetWait`, `Ipc*`, `Rom*`, `LoadElf` past the null check) are left to the M3 fake hosts.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 582 passed; 0 failed`.
- `cargo xtask check > m0-gate.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

### M1 — futures report their own result

`FutureReport { Nothing, Message(Message), Status(i32), Failed(ErrorCode) }` and a default `Future::report` landed in `future/mod.rs`. `TaskCompletionFuture::report` returns `Status(self.status())`; `IpcMessageFuture::report` maps `result()` to `Message(m)` / `Failed(ErrorCode::from(e))`. The `WaitFuture` arm became one `match future.report()` — the two `downcast_ref` calls and the imports of `IpcMessageFuture` and `TaskCompletionFuture` are gone from the syscall file. The rewrite keeps every bit: message written only when `out_ptr != 0`, a failed IPC future ignores `out_ptr`, status written when `out_ptr != 0`, `Nothing` and unconsumed-outcome paths return `0`, errors go through `ErrorCode::to_reg()`.

Tests: `message_future.rs` gained a test module — message ready, error set, unfilled (reports `IpcReceiveNoMessagesAvailable`); `future/mod.rs` gained the stamped-status report and the default `Nothing` for `TimeFuture` and `WaitsetFuture`. The M0 `WaitFuture` characterisation tests (untokenized handle, waitset leaf, completed plain future) passed **unchanged** — the neutrality check the plan asked for.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 587 passed; 0 failed` (+5).
- `cargo xtask check > m1-gate.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

### M2 — the `UserMemory` port

`syscall.rs` became `syscall/mod.rs` (`git mv`, content otherwise unchanged) and `syscall/user_memory.rs` joined it: `UserAddr`, the `UserMemory` trait (twelve methods shaped to the real call sites — the plan's list plus `read_str` for `Print`), the zero-sized `KernelUserMemory` adapter and a `FakeUserMemory` for tests. Every arm now borrows user memory only through `user`: `Print` reads a str, `WaitFuture` writes message/i32, `LoadElf` takes the boxed ELF then reads the blob (the box is still taken **before** the blob checks — the trap holds), `IpcConnect`/`IpcBind` take the boxed name, `IpcSendMessage` copies the envelope by value, `IpcDataWrite`/`IpcDataRead` borrow the payload, `RomMap` writes the `RomRef`, `WaitsetWait` writes the event, `PortIn`/`PortInBlock`/`PortOutBlock` write/read through the port words. `take_kernel_box` is gone — `UserMemory::take_boxed` owns the read-and-`dealloc_owned` pair and keeps the slab-heap rationale link. The remaining `unsafe` in the syscall file: the two allocator calls in `Alloc`/`Dealloc`, which are not user dereferences and move with the memory host in M3.

New rationale page: `docs/rationale/user-memory-access.md` — no MMU separation, the caller task parked behind every borrow, one borrow live at a time, pointer validation out of scope.

- `unsafe` baseline: `cargo xtask check-style` reported `unsafe: kernel dropped from 389 to 371` before `user_memory.rs` was tracked; after `git add` the honest count is **379** (down 10 from 389: the 20 syscall-file tokens became 8 adapter + 0 fake + 2 allocator). `cargo xtask check-style --update-baseline` written to `xtask/style-baseline.txt` in this commit. `--allow-increase` was never passed.
- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 590 passed; 0 failed` (+3 fake round-trip tests; every M0 characterisation test still passes unchanged — `Alloc`/`Dealloc` included).
- `cargo xtask check > m2-gate.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

### M3 — domain split

(one entry per domain commit: tests added, gate output)

#### M3.1 — futures

`syscall/futures.rs`: `FuturesHost` (is_waitset, wait_future, is_completed, wait_waitset, create_waitset, attach, detach, drop_waitset), the `Request`/`Decoded` split — invalid packed handles and untokenized Drop answer as `Decoded::Reply` from the pure `decode`, everything else becomes a `Request` — and `handle<H: FuturesHost>`. `syscall/hosts.rs` holds the zero-sized `KernelFuturesHost` forwarding to `kernel()`/`services()`, and the `current_group_owner` rule moved there (one home until the process host absorbs it). The trap held by test: `wait_future` runs strictly after `is_waitset` (call sequence asserted), and the handler keeps no borrow across the blocking host call. `waitset_attach_error` became `futures::attach_error`.

Tests (+11): decode replies without requests; waitset-leaf before block; already-consumed; message written only with an out-pointer; status written, failure writes nothing into a sentinel; bare future → 0; is_completed; create pack/capacity; all four attach/detach error mappings; waitset-wait event/sentinel/err; drop-through-host.

- `cargo test -p kernel --lib` → `601 passed; 0 failed` (+11; every M0 characterisation test unchanged).
- `cargo xtask check` → `0`, `==> check: all stages green`.

#### M3.2 — memory

`syscall/memory.rs`: `MemoryHost` (`alloc_for_caller_group(layout)`, `dealloc_owned(ptr, layout)`), `decode` turning `Layout::from_size_align` failures into `Decoded::Reply(0)` and valid pairs into requests, `handle<H: MemoryHost>` with no `UserMemory` parameter — neither Alloc nor Dealloc touches user memory. `KernelMemoryHost` in `hosts.rs` keeps the caller-group lookup inside `alloc_for_caller_group` (the "no group → 0" rule) and the allocator calls behind two `unsafe` blocks, each with a `///` linking `docs/rationale/group-stamped-program-memory.md`. The plan's grep (`unsafe` in `syscall/*` only in `user_memory.rs` + host structs) holds: mod.rs is at 0 `unsafe` tokens; the crate count stays **379** (2 tokens moved files, none added), so no baseline change.

Tests (+5): malformed layouts answer without a request (both syscalls, zero-align too); valid layouts become domain requests and a foreign request decodes to `Reply(0)`; alloc answers the host pointer; alloc answers zero when the host finds no group; dealloc hands pointer+layout back and answers zero. The three M0 alloc/dealloc characterisation tests (real allocator through `handle_syscall`) passed **unchanged**.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 606 passed; 0 failed` (+5).
- `cargo xtask check > /tmp/opencode/m32-check.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

#### M3.3 — rom

`syscall/rom.rs`: `RomHost` (`map()`, `release()` — the caller's group is the host's business, not the wire's), `decode` turning both calls into requests with no numeric validation to do, `handle<H: RomHost>` keeping the unconditional `write_rom_ref` on success and the `Err → to_reg` mapping. `KernelRomHost` in `hosts.rs` keeps the group-or-`RomNotOwner` rule through one private `caller_group()` helper shared by both methods — the rule the old arms restated twice now has one home.

Tests (+4): both calls decode (a foreign request decodes to `Reply(0)`); map writes the view through user memory and answers 0; map answers the host error with a sentinel proving nothing was written; release answers host bytes or error.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 610 passed; 0 failed` (+4).
- `cargo xtask check > /tmp/opencode/m33-check.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

#### M3.4 — port

`syscall/port.rs`: `PortHost` with the authorization methods separate from the raw io (`authorize_single`/`authorize_block`/`acquire`/`release` + `read`/`write`/`read_words`/`write_words`) — required by the order the old arms fixed: `PortIn` answers an authorization error **before** the null-out-pointer check, and never reads the hardware when `out_ptr` is 0. `KernelPortHost` forwards to `portio::authorize_*` and `kernel().port_io`/`port_pool`.

The wall came down (the M0 spike's finding): `Kernel::port_io`/`port_pool` lost all four `#[cfg(not(test))]` gates in `kernel.rs` (fields, `Kernel::new` reads and struct literal) — the field gating was circular bookkeeping, the fields accept any stub; the `use crate::platform::portio::{PortIo, PortRange}` import ungated with them; the kernel test module gained `StubPortIo` (returns 0, absorbs writes) and `install_stub_kernel` passes it with `port_pool: &[]`. The `#[cfg(test)] Ok(_) => 0` wildcard in `handle_syscall` died with the five gated arms, and `PortRelease` routed with its siblings.

Tests (+7 fake, +2 characterisation): every call decodes; authorization answers before the out-pointer (no read recorded); null out-pointer reads nothing; in reads-then-writes, out writes after authorization; blocks move words both ways; a block refused authorizes without io; acquire/release map 0-or-error. New `handle_syscall`-level tests that were **impossible before the wall fell**: `PortIn` with an ungranted task → `PortAccessDenied` through `KernelPortHost` and the real grant table; `PortOut` width 3 → `PortRequestInvalid` before any write.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 619 passed; 0 failed` (+9).
- `cargo xtask check > /tmp/opencode/m34-check.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`. `grep 'cfg(test)' kernel/src/syscall/` is empty; `unsafe kernel 379` unchanged.

#### M3.5 — ipc

`syscall/ipc.rs`: `IpcHost` (connect, disconnect, bind, send_message, receive, accept, write_data, read_data, release_data — the caller task and `current_group_owner()` resolve inside `KernelIpcHost`), `decode` doing every `from_packed` gate with its exact error (`Disconnect` absent is silently 0; `Receive`/`Accept` → `Unknown`; `WriteData` → `IpcSendConnectionNotFound`; `ReadData`/`ReleaseData` → `IpcDataNotFound`), and `handle` keeping the traps: `Connect`/`Bind` `take_boxed` the name cell **before** the manager answers, `Send` reads the envelope first, `Read` borrows the user destination before the manager fills it. `KernelIpcHost` converts every manager error with the same `ErrorCode::from`.

Tests (+8): all six handle-error replies; valid-handle decodes incl. raw name/envelope cells; connect/bind prove the box is taken (counter) and the name reaches the manager; send copies the envelope by value then maps 0-or-error; receive/accept pack-or-capacity; write forwards the exact payload bytes; read answers the byte count written into a real destination; disconnect/release answer zero through the host.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 627 passed; 0 failed` (+8).
- `cargo xtask check > /tmp/opencode/m35-check.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

#### M3.6 — process (+ the Irq arms into port)

`syscall/process.rs`: `ProcessHost` (`print`, `now`, `sleep`, `spawn`, `task_yield`, `terminate -> !`, `load_elf`, `kill`), `decode` answering the register-only rejections (`Exit` code beyond `MAX_EXIT_CODE` → `ExitCodeOutOfRange`; `LoadElf` null cell → `u64::MAX`; untokenized `Kill` → `TaskKillTargetTerminated`) and typing the rest, `handle` keeping the LoadElf trap exactly: box taken first (rejected calls still free it), limit check, malformed check, `validate_arguments_blob`, `first_argument`, then the host. The ELF rejection `kprintln` moved into `KernelProcessHost::load_elf` (`inspect_err`) — under `cfg(test)` the default output `Once` is unset and printing unwraps to panic, so the log line (identical string, same device, same moment) belongs to the kernel edge. `Exit` diverges through the host; the fake panics recognisably.

`syscall/port.rs` also gained `irq_subscribe`/`irq_clear` (the plan's port-domain grouping); `KernelPortHost` maps `InterruptError::{InvalidIrq, Unsupported}` as the old arms did.

`syscall/mod.rs` is now pure routing: one arm per domain, `Err(_) => 0`; `kernel`/`services`/`ErrorCode`/`FutureHandle` imports moved into the `#[cfg(test)]` module — no production global is named outside `hosts.rs` (plus the `take_boxed` free half in `user_memory.rs`, by M2 design).

Tests (+9 process, +1 port): register-only decodes; the three decode rejections; print/now/yield; sleep capacity, spawn pack/max; the box-before-checks proof (rejects with `blob_ptr == 0` and oversize still take the box — counter 2, host never called); valid blob reaches the host with name `"rxfs --doom"` (the whole first argument, as `first_argument` defines it) and the exact elf/blob lengths; malformed blob and host rejection answers; kill maps both errors; exit panics through the fake; irq decode and controller-error mapping.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 637 passed; 0 failed` (+10).
- `cargo xtask check > /tmp/opencode/m36-check.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

### M4 — documentation

New `docs/architecture/syscall-edge.md`: the invariants (routing-only `handle_syscall`; pure `decode`; no `unsafe`/`services()`/`kernel()` in `syscall/*` except the `UserMemory` adapter's dereferences and its `take_boxed` free and the `hosts.rs` production structs; caller/group resolve inside hosts; `Future::report`; the fixed orders) and the design narrative. `AGENTS.md` gained the matching invariants-index line. `docs/rationale/x86_32-int80-entry.md` still matches: the `handle_syscall` signature and the IF window are unchanged. No doc elsewhere mentioned `take_kernel_box` or the syscall arms.

- `cargo xtask check > /tmp/opencode/m4-check.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

### V — merge evidence

### V — merge evidence

Quiet-host gate first: `pgrep -x 'qemu-system-x86'` → 0 processes; load 0.57 on 4 cores.

- `cargo xtask verify > /tmp/opencode/verify.log 2>&1; echo $?` → `0` (elapsed 6 min 28 s from the chain's start/end stamps, warm target). Tail: `==> verify: gate, build, integration on every arch, and boot-test all green`; `==> boot-test: 26 checkpoints, 0 failures, 0 skipped`. `[IRQGUARD]` appears 0 times; `FAILED` lines 0 across the whole log (4202 `test ... ok` lines total).
- Per-arch integration: x86_64 stage 2101 ok / 0 failed; x86_32 stage 2101 ok / 0 failed (kernel lib 637 both arches). The edge's suites, x86_64 / x86_32: `shell_single_shots` 1/1 ok, `ipc_ping` 1/1, `ipc_bulk`+`ipc_random` 1/1, `boot_and_exit_status` 1/1, `ctrl_c` 1/1, `elf_launch_failure` 2/2, `disk_boot` 4/4, `ata_identify`/`ata_read`/`ata_write` 1/1 each (`ata_stress` opt-in, ignored on both), `ne2k_smoke`/`ne2k_watch` 1/1 (`ne2kd`'s and `atad`'s real `PortAcquire`/`PortIn`/`PortOut` traffic drives `KernelPortHost` in these boots), `ip_slirp`/`arp_slirp` 1/1, `rom_release` 1/1, `ted_edit` 6/6, `vfs_hdd_flow` 1/1. Bench/measure suites ignored as designed.
- Release kernel size after the seam: x86_64 `target/rosx/release/rosx` **1,380,816 bytes**; x86_32 `target/rosx-i486/release/rosx-x86_32` **281,636 bytes**. No size floor is pinned in the repo, so nothing to ratchet; the numbers are recorded for the PR.

## Review round (comments on `c2fad97`, 2026-12-04)

One commit per comment per the design-review checklist. Decisions taken inside fixes:

- Rule-change provenance (review 4803379145): `c2fad97` (AGENTS.md comment rule clarified to "permission, not a duty"; `docs/rules-ledger.md` row) was proposed by the retro step-end mode and **approved by the maintainer in conversation before landing**; the commit is its own change set as AGENTS.md Autonomy requires. The PR's Commits table now lists it.
- Shared `Decoded<R>` lives in `syscall/mod.rs` (one enum, six users). For the foreign-number arm the review offered `unreachable!()` or per-domain tests; the choice is **`unreachable!()`**, because the routing commit that follows replaces the duplicated variant lists with one exhaustive `domain(num) -> Domain` the compiler checks — a `decode` can then never be reached with another domain's number, and tests would only pin behaviour that no caller can produce. (review 4803379097)
- Typed `UserAddr` request fields: the review named `process.rs`, `ipc.rs`, `port.rs`, `rom.rs`; `futures.rs` carried the same raw-`usize` `out_ptr` pattern and got the same fix in the same commit, since the plan rule is "each `Request` carries typed fields". `memory::Request::Dealloc { ptr }` stays `usize` on purpose: it is a kernel-allocator block token handed back to `dealloc_owned`, never dereferenced through `UserMemory` — which is why the review excluded it too. (review 4803379084)
- Envelope copy (review 4803379133): the review offered "return a borrowed `&Message`" or "keep the copy and correct answer 4". The choice is the **borrow**: a stack copy was never in the base code (`unsafe { &*(arg1 as *const Message) }`), so the borrow restores pre-seam behaviour instead of adding a copy to correct a sentence about it. Cost: one new adapter primitive (`borrowed<T>`), so the kernel `unsafe` baseline moves 379→380 with the decision record `docs/decisions/gate-baseline-unsafe-raised-2026-12-04.md`. The plan's "never --allow-increase" was written for the refactor itself; this increase is review-requested and sanctioned through the gate's own command.
- Verification re-run after all review commits: quiet host first (`pgrep -x 'qemu-system-x8'` → 0, load 0.12 on 4 cores), then `cargo xtask verify` — **exit 0** (5 min 33 s warm, full log kept). An earlier first attempt failed on `boot_and_exit_status` with `RESET FAILURE … the ps table never ended at a prompt` after a 33 s boot; the same kernel binary then passed that suite in 7 s, and the full re-run was clean — a slow first boot, not a behaviour change. Final evidence: gate + builds + `check-isa` (kernel and 43 user ELFs 486-clean) + integration on both arches + boot-test all green; **x86_64 2104 passed / 0 failed, x86_32 2104 passed / 0 failed** (kernel lib 640 both); boot-test 26/26; `[IRQGUARD]` silent. Release kernel after the review round: x86_64 1,383,584 B, x86_32 286,940 B (the pre-review V numbers were 1,380,816/281,636; the typed fields, `domain()` and the borrow primitive measure a small size change, no behaviour change).
- Real fake (review 4803379124): `FakeUserMemory` no longer forwards to `KernelUserMemory`. It owns a leaked `Vec<u8>` arena, bounds-checks every address against it, and records each value write as `(address, little-endian bytes)`; the `WaitFuture`, `PortIn`, `RomMap` and `WaitsetWait` tests now assert on that log. The limit the plan's "plain Vec<u8> arena" cannot reach: the `UserMemory` trait hands out `&mut [u8]`/`&mut [u16]` borrows tied to `&self`, which a safe `RefCell<Vec<u8>>` cannot do — the fake views its own leaked arena through four bounds-checked raw-view primitives, so the kernel `unsafe` baseline moves 380→384 (all test-only, records `docs/decisions/gate-baseline-unsafe-raised-2026-12-04-2.md` and `gate-baseline-comments-raised-2026-12-04.md`). Writes through a returned `&mut` borrow land in the arena — asserted via `bytes_at` — but cannot be logged individually; only the value-taking `write_*` methods record.

## Second review round (comments on `af60386`, 2026-12-04)

- Comments baseline (review 4805326884): the `FakeUserMemory` struct and `alloc` carried doc comments on safe items, which the comment rule forbids and the baseline raise merely papered over. Both comments deleted; `check-style --update-baseline` (no raise) dropped `comments kernel/src/syscall/user_memory.rs 4` from the baseline; the decision record `gate-baseline-comments-raised-2026-12-04.md` is deleted with it. The arena/record explanation lives here and in the PR description instead.
- Real layout in the fake (review 4805326895): the three hand-written encoders (`write_message`, `write_wait_event`, `write_rom_ref`) are deleted — each now `poke`s the value into the arena with the fake's `ptr::write` and records the arena bytes after the write, so the log is the type's memory image whatever its layout. A new test pins every recorded byte string against `core::slice::from_raw_parts` of the written value; that is one test-only `unsafe` block, kernel 384→385, record `docs/decisions/gate-baseline-unsafe-raised-2026-12-04-3.md`.
- Size audit (review 4805326900), x86_32 and x86_64 release kernels, each commit rebuilt with `cargo build --release -p <kernel> --target <spec>` (ELFs and build logs kept):

  | Commit | x86_32 | Δ | x86_64 | Δ |
  |---|---|---|---|---|
  | `325cf5f` (pre-refactor base) | 268,796 | — | — | — |
  | `276e85a` (= `d9fb41e^`, end of M-stage) | 281,636 | — | 1,380,816 | — |
  | `d9fb41e` (shared `Decoded` + `unreachable!("…")` messages) | 286,792 | **+5,156** | 1,383,552 | **+2,736** |
  | `ad9b769` (`domain()`) | 286,940 | +148 | 1,383,664 | +112 |
  | `bdfa463` (typed fields) | 286,852 | −88 | 1,383,648 | −16 |
  | `d93060b` (borrowed envelope) | 286,940 | +88 | 1,383,584 | −64 |
  | `2079b7f` (fake, test-only) | 286,940 | 0 | (no production change) | 0 |
  | head with bare `unreachable!()` | 282,844 | −4,096 | 1,383,464 | −120 |

  The biggest riser is `d9fb41e`, named by the audit. Cause, measured on the saved ELFs: the six `unreachable!("domain() routes every other number elsewhere")` arms embedded per-site panic-format code and merged `.rodata` copies of the string (`strings` found three copies of the 85-byte message; `276e85a` → `d9fb41e` sections: `.text` +288, `.rodata` +760, `.data` +64 on x86_32). The file-size jump exceeded the content jump because the kernel ELF aligns file offsets to 0x1000 — 1.1 KB of content crossed a page boundary and cost 5 KB of file. Per the review, the messages became bare `unreachable!()`: x86_32 dropped one full page (286,940 → 282,844) and the review round's remaining real cost over `276e85a` is `.text` +176 / `.rodata` +208 / `.data` +32 = 416 B; x86_64 keeps the merged string in one copy only, so its 2,736 B rise was mostly the `Decoded`/decode codegen reshuffle and the bare form recovers 120 B file / 200 B content, leaving `.text` +416 / `.rodata` +1,016 / `.data` +96 = 1,528 B real, left **unattributed** by the maintainer waiver below. Final sizes recorded above and in the PR description.

## Verify after the second review round

Quiet-host gate first (`pgrep -x 'qemu-system-x8'` → 0, load 0.10 on 4 cores), head `ecb2ea0`. The first full `cargo xtask verify` died at exit 101 on the documented slow-first-boot flake — `fat_partition_flow` timed out after 60 s waiting for `rose>` with an empty captured-output tail; the same binary passed that test standalone in 8.5 s. The clean re-run on the same head is the evidence: **exit 0**, 21:42:21 → 21:47:53 (5 min 32 s warm), 202 test-summary lines all ok with 0 failures, kernel lib 641 passed, integration x86_64 2,105 / x86_32 2,105 passed 0 failed, `check-isa` kernel and 43 user ELFs 486-clean, `==> boot-test: 26 checkpoints, 0 failures, 0 skipped`, `[IRQGUARD]` silent (0 occurrences), release kernels 1,383,464 B (x86_64) and 282,844 B (x86_32), matching the audit table. Log: `/tmp/opencode/review2-verify3.log`.

## Third review round (comments on `4af9f12`, 2026-12-05)

- Safe real-layout test (review 4807569992): the `from_raw_parts` in `the_recorded_bytes_are_the_written_value_real_layout` was an `unsafe` the test did not need — both sides of its comparison come from the same `poke`-written memory image, and with the hand-written encoders gone the layout-drift risk it guarded is gone. The `raw` closure is deleted; the test now reads each value back through the safe fake surface (`read_message`, `take_boxed`) and compares the recorded writes with `bytes_at` for the same address and length. It still fails if a `write_*` records bytes it did not put in the arena or stores a value the trait's reader cannot see. `unsafe kernel` ratchets 385 → 384 with a plain `--update-baseline`, and `docs/decisions/gate-baseline-unsafe-raised-2026-12-04-3.md` is deleted. Answer 6 in the PR description carries the corrected count.
- Size audit (review 4807570004) — **waived by the maintainer** (reply 4807738170): the manual comparison is brittle, so the `08ff6c7` base was not built and the +12,840 B before the review round and the x86_64 cause are left unattributed — the numbers above stay as recorded measurements, nothing more. The retirement goes to `docs/todo/replace-kernel-size-audit.md`, linked from the plan's Risks; PR answer 7 now says recorded, not attributed.
- Rule-change provenance (review 4807569998): `4af9f12` (the `comments`/`allow` ratchet refusal, the AGENTS.md sentence and the ledger row) was proposed by the retro step-end mode on 2026-12-04 and **approved by the maintainer in conversation before landing** — the reply was "Go ahead". It is outside this plan's scope, which is exactly why it is its own commit and its own report, the same pattern as `c2fad97` above; the PR description's Semantics section carries the gate-change line.
- Lesson provenance: this round's friction lesson — a suite verdict belongs to the head it ran on, because `verify` runs the gate — landed in AGENTS.md Toolchain notes with a ledger row, **approved by the maintainer in conversation before landing** ("Go ahead and incorporate the lesson", 2026-12-05), in its own commit.
- Test-name nit (review 4808327122): `the_recorded_bytes_are_the_written_value_real_layout` became `the_fake_reads_back_what_it_recorded_writing` — the name now says the round trip the test proves. The final assertion's byte half compared the record with `bytes_at` of the same arena the recorder read from, so it was dropped; the assertion keeps the recorded address and length per poked write in order, which no other test pins for the `poke` path.

## Verify after the third review round

Head `13c0104` — after the safe-test rewrite (`89be2f4`), the waiver close-out (`11dae8b`) and the provenance entry; the only later commit is this record itself. Quiet host first (`pgrep -x 'qemu-system-x8'` → 0, load 0.36 on 4 cores), then `cargo xtask verify`, captured with the exit code: **exit 0**, 00:39:34 → 00:45:11 (5 min 37 s warm), log `/tmp/opencode/r3-verify.log`. 202 test-summary lines, all ok, 0 failures; integration x86_64 2,106 / x86_32 2,106 passed 0 failed; kernel lib 641 both arches; `check-isa` kernel and 43 user ELFs 486-clean; `==> boot-test: 26 checkpoints, 0 failures, 0 skipped`; `[IRQGUARD]` silent (0 occurrences). Release kernels 1,383,464 B (x86_64) and 282,844 B (x86_32) — byte-identical to the audit's head row, as expected from test-only and record-only commits after `4af9f12`.

## Verify after the nit (review 4808327122, head `17303c9`)

The nit touches `kernel/` (a `#[cfg(test)]` module), so per the head-validity rule the evidence was re-taken. Quiet host (`pgrep -x 'qemu-system-x8'` → 0, load 0.36 on 4 cores). Attempt 1 died at exit 101 on the documented slow-first-boot flake — `boot_and_exit_status` `RESET FAILURE … the ps table never ended at a prompt` after 33.17 s, the first boot of the just-rebuilt kernel; the lesson from `af60386` was followed: the same prebuilt binary passed that suite standalone in 7.44 s, then the full clean re-run came back **exit 0**, 02:11:17 → 02:16:49 (5 min 32 s), 202 summary lines all ok with 0 failures, integration x86_64 2,106 / x86_32 2,106 passed 0 failed, `check-isa` clean, boot-test 26 checkpoints 0 failures, `[IRQGUARD]` silent, kernels byte-identical again at 1,383,464 B / 282,844 B — the proof that a test-module rename changes no production byte. Logs: `/tmp/opencode/r4-verify.log` (attempt 1), `/tmp/opencode/r4-rerun-suite.log`, `/tmp/opencode/r4-verify2.log` (the evidence).

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | first `cargo test -p kernel --lib` failed: two `WaitsetDetach` test calls missed the 4th `handle_syscall` argument | TASK | 1 round
M0 | drafted a test with an `unsafe` block, then recalled AGENTS.md counts `unsafe` in `cfg(test)` code; replaced with a group-accounting assertion before the gate | MISSING-FACT | 0
M1 | test build failed: `use crate::future::Future` unused in syscall.rs — methods on `dyn Future` need no trait in scope | TASK | 1 round
M2 | first `check-style` said the new rationale page "is not linked from any doc comment": the scan reads `git ls-files`, so `git add` must precede the baseline update (AGENTS.md says this; I ran the style check first anyway) | TASK | 1 round
M3.1 | decode test first asserted `SHAPED_BUT_ABSENT` would fail `from_packed`: it only fails at `raw >= ERROR_BIT`, so "absent" errors come from the registry/host, never decode | MISSING-FACT | 1 round
M3.1 | error-table test needed `[(fn() -> AttachError, ErrorCode); 4]`: `AttachError` is not `Copy`, so closures (not values) must populate the array | TASK | 1 round
M3.1 | one routing edit matched too little context and duplicated a match arm; second edit to remove the copy | TASK | 1 round
M3.2 | compile failed on `unsafe { alloc_with_owner(..) } as usize` — a cast directly on an unsafe block needs parentheses, which the original arm had and transcription dropped | TASK | 1 round
M3.2 | had to read `xtask/src/check_style.rs` to confirm the doc-comment rule (an `unsafe` item needs no comment; a comment on one must link a rationale page) before writing `KernelMemoryHost`, and re-read the plan's DoD sentence to confirm the host-struct exception covers those allocator `unsafe` blocks | MISSING-FACT | 1 read
M3.3 | test build failed: `use std::format;` copied from the futures test module but `format!` never used — rom fake records literal strings | TASK | 1 round
M3.5 | first fake-host draft funnelled every result through one `Vec<usize>` and mis-typed `bind`/`write_data`; replaced with per-type result queues before compiling | TASK | 1 round
M3.6 | the process-routing edit matched the Print..Exit block but left the pattern header dangling over the Alloc arm plus four stale arms; one repair edit | TASK | 1 round
M3.6 | two test failures taught: `first_argument` yields the whole first argument (`"rxfs --doom"`, not the program name) and `kprintln!` unwraps to a panic under `cfg(test)` (the default-output `Once` is set only in production) | MISSING-FACT | 1 round
V | three tries to pair `Running tests/<name>` with its `test result` line (`grep -A` too short, `paste` off-by-one) before an awk state machine worked; the verdict itself never needed it — the exit code and the 0-failure greps were the evidence | TASK | 2 rounds
review (4803379084) | the batch sed to type request fields left three sites for the compiler to find — two raw-integer decode asserts in `port.rs` and the `blob_ptr == 0` handler comparison that needed `.0` | TASK | 1 round
review (4803379084) | ran `cargo test -p kernel --lib` without `-- --test-threads=1` once and got the parallel stub-kernel race (`error: test failed`); AGENTS.md states the flag and I dropped it | ENV-TRAP | 0
review (V re-run) | first `cargo xtask verify` attempt died on `boot_and_exit_status` `RESET FAILURE … never ended at a prompt` after a 33 s first boot on a quiet host; same binary passed the suite in 7 s and the re-run was green | ENV-TRAP | 8 min
review (4805326884) | `check-style --update-baseline` in the fake commit silently added a `comments kernel/src/syscall/user_memory.rs 4` line for the two safe-item doc comments, and the auto-written decision record reused the unsafe-raise wording — the gate records a raise it should have refused to need; only the review caught that the `comments` baseline only ratchets down | ENV-TRAP | 1 review round
review (4805326895) | after running `git add -A` and before committing, the `--update-baseline --allow-increase` command wrote the baseline line and its decision record; the commit missed both files and needed an amend — baseline commands must run before staging | TASK | 1 round
review (4805326900) | the M-stage log recorded the x86_32 kernel-size rise as a single number with no per-commit attribution, and the number itself went stale at review time; the review demanded an audit and the audit found `d9fb41e`'s `unreachable!("…")` messages (1.1 KB content, +5,156 B file through 0x1000 alignment) | UNGUARDED | 1 review round
review (V re-run 2) | second occurrence of the slow-first-boot flake the same session documented in `af60386`: first `cargo xtask verify` died on `fat_partition_flow`'s 60 s prompt timeout with an empty tail on a quiet host; same binary passed standalone in 8.5 s and the clean re-run was green — the documented lesson confirmed on its second boot | ENV-TRAP | 8 min
review (4807569992) | added a test-only `unsafe` and a decision record when a safe comparison (read back via `take_boxed`/`bytes_at`) achieved the same pin — should have tried the safe form before raising the ratchet | TASK | 1 round
review (4807569998) | the `4af9f12` gate change was approved in conversation but the approval was never recorded in the impl log, unlike `c2fad97`; a rule change needs its provenance written down in the commit it lands in, not just in chat | MISSING-FACT | 1 round
review (4807570004) | the size audit chose `325cf5f` as base instead of the PR merge-base `08ff6c7`, so the +12,840 B conflated PR #207 with the seam, and the x86_64 cause was asserted from section deltas rather than proved — both later waived by the maintainer, manual audit retired to a todo | MISSING-FACT | 1 round (waived)
review (4807570017) | verify ran on `ecb2ea0` while the PR head had moved to `4af9f12`, which changes `xtask` (the gate) — treat any commit touching the gate or kernel as requiring a fresh full verify before the evidence is citable, and record the head SHA with the run | MISSING-FACT | 1 round
review (4808327122) | the verify re-run for the test-only nit hit the slow-first-boot flake on `boot_and_exit_status` (33.17 s first boot vs 7.44 s standalone, the documented `af60386` pattern); the lesson's own procedure — failed suite first against the same kernel, then full re-run — resolved it on the first try | ENV-TRAP | 8 min
