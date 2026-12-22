# Unified I/O windows — implementation evidence log

Parent document: `plans/unified-io-windows.md`. Base: `main@ca6f913`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- 2026-12-20: the maintainer approved the M3 wire values: `IoAcquire = 48`, `IoRelease = 49` (38/39/46/47 retired) — the io numbers renumbered to 50/51 on 2026-12-22, see the collision decision below —, `IoSpace` as `Port = 0` and `Memory = 1`, and the out-struct `#[repr(C)] IoGrant { base: usize, space: usize }`. The five `Io*` error code values stay open until M3 and are confirmed then.
- 2026-12-21: the maintainer confirmed the five `Io*` error code values at M3: `IoAccessDenied = 0x0501`, `IoRequestInvalid = 0x0502`, `IoRangeNotInPool = 0x0503`, `IoRangeBusy = 0x0504`, `IoGrantTableFull = 0x0505`. Slots `0x0506–0x050A` stay retired and decode to `Unknown`, so a stale peer is honestly refused rather than silently misread.
- 2026-12-21: M4 design choices, recorded before the code. (1) The unified authority reuses M1's `GrantTable` instantiated with `IoRange`; idempotency is covers-based and space-aware for both spaces — `GrantRange::contains` requires the same space plus numeric containment — which retires the MMIO authority's exact-match quirk (M1 kept it only to avoid moving behaviour). (2) `overlaps` is numeric and space-blind: the pool invariant (no `Port` entry numerically overlaps a `Memory` entry) makes a cross-space busy answer unreachable through real pools, and within a space it is the standard rule. (3) `IoRelease(base, len)` carries no space; the authority recovers it from the pool — the only holder of the space knowledge — and a release of a range the pool does not name answers `IoRangeNotInPool`. A granted range is always contained in exactly one pool entry (acquire enforced it), so a legitimate release always finds its space. (4) `IoAcquire` refuses a null out-pointer *before* consulting the table: unlike `PortIn`'s authorize-then-refuse order, acquiring mutates the table, so a call that cannot report its grant must not create one. (5) The `ERROR_BIT` ceiling is gone: the grant answers `{ base, space }` through the out-pointer, so the base is never a success token; a unit test acquires at `ERROR_BIT` in a `Memory` pool. (6) `usrlib`'s space-checked constructors (`acquire_port`/`acquire_memory`) release the grant before answering `IoError::WrongSpace`, so a wrong-space probe leaks no grant until task exit. (7) The probe app `mmio` gained optional `<base> <len>` arguments and uses the space-agnostic `IoWindow::acquire`; the plan's "mmio probe uses `acquire_memory`" cannot serve the plan's own x86 success case (see the M5 deviation below).
- 2026-12-21: **revision of M4 decision (3)**, after the x86_64 suite caught the regression it caused. The single-entry rule — "acquire finds the single pool entry containing the request (two entries → `IoRangeNotInPool`)" — was settled on the M0 disjointness claim, which was wrong (see the correction at Unverified claim 3): the real x86 pool contains `0x3F6` inside `0x280–0x3FF`, and the old authority admitted any containing entry (`.any(contains)`), so atad acquired `0x3F6` on the overlapping pool for the life of the system. The rule is now: **the first containing entry in pool order names the space; no containing entry answers `IoRangeNotInPool`** — the old admission semantics, with the pool supplying the space. Under the pool invariant (no `Port` entry overlaps a `Memory` entry numerically) every containing entry of a real request shares one space, so the first-match answer is space-unique for any real pool; a synthetic cross-space overlap pool pins the ordering rule itself (`the_first_containing_entry_names_the_space_when_two_differ`), and the atad-shaped two-entry case pins admission (`acquire_contained_in_two_pool_entries_is_admitted_by_the_first_entry`). Release resolves through the same `space_of`, so a granted range always releases; decision (3)'s "always contained in exactly one pool entry" becomes "contained in at least one, the first named", which keeps the release guarantee.
- 2026-12-21: design-review for M0. `docs-for.sh` on the changed tree lists `docs/architecture/disk-and-blockd.md` (its `PortAuthority` claims — exclusive across tasks, pool-bounded, idempotent for the holder, released on `PortRelease` or at task termination — stay true: M0 adds one test, no behaviour) and checklist section `2. Ownership and routing` plus `always` (answer the seven review questions before the PR opens). No stop-and-ask trigger fires. Rules the test must keep true: test code follows the production rules (no comments, no `#[allow]`, final newline); no new `unsafe`; the test names no lower-layer concrete type beyond the module's own `PortAuthority`.
- 2026-12-21: the impl log header said `Base: main@63ca205`, a stale ancestor of the real base. The plan and `resume.sh` both record `main@ca6f913`; the header now says so.
- 2026-12-22: **the io syscall numbers are renumbered 48/49 → 50/51**, at the merge of `origin/main` into the branch. #238 (merged to `main` on 2026-12-22, after this branch confirmed 48/49 on 2026-12-20) took `IpcListClasses = 48`/`IpcListServices = 49`; the maintainer chose to yield the lower pair rather than rewrite an already-merged wire (release assets were cut from `main` the same day), so `IoAcquire = 50`, `IoRelease = 51` take the next free numbers. 38/39/46/47 stay retired; `IoSpace`, the `IoGrant` out-struct and the five `0x05xx` error codes are unchanged (the `Io*` codes never collided — #238's IPC codes live in `0x01xx`). The renumber touches `system/src/syscall_numbers.rs` (enum, `TryFrom`, the round-trip test) and the two doc paragraphs that name the numbers; nothing else in the wire moves. The merge also reconciled #238's class-based IPC registry and #239's `init.cfg` boot (which deleted `system`'s `boot_plan` module and its 21 tests) with this branch's io work — see the Merge resolution section.

## Milestones

### M0 — pin the behaviour

Edits, then the gate: the exact command, the result and what it proves.

**Edit.** `kernel/src/port_authority.rs`: one new test, `grant_at_the_top_of_the_port_space_has_no_error_bit_cap`. A pool entry at `0xFFFC–0xFFFF`; acquire succeeds; `authorize_single` succeeds at both the top port and a four-byte access at the grant base; a request at `ERROR_BIT` is refused `PortRequestInvalid` by the port-space bound. No production code changes.

**Unverified claim 1 — settled: the port grant has no `ERROR_BIT` cap.** `MmioAuthority::acquire` refuses any range whose end reaches `ERROR_BIT` (2^31) because it answers the base as its success token. `PortAuthority::acquire` has no such check; its only bound is `PORT_SPACE = 0x10000` in `validate_pair`, and `0x10000` sits far below `ERROR_BIT`, so the port space can never reach the error band. The `ERROR_BIT` value itself is refused as `PortRequestInvalid`. Pinned by the new test.

**Unverified claim 2 — settled: every caller of the old names.** `grep -rn "port_acquire\|port_release\|mmio_acquire\|mmio_release\|PortError\|MmioError" --include=*.rs .` (excluding `.claude/`), matches per file:

- `usrlib/src/error.rs` (28): the `PortError` and `MmioError` definitions.
- `usrlib/src/mmio.rs` (26): `MmioWindow`.
- `usrlib/src/syscall.rs` (17): `port_in`, `port_out`, `port_acquire`, `port_release`, `mmio_acquire`, `mmio_release`, plus the block variants `port_in_words`/`port_out_words` that stay.
- `apps/ne2kd/src/dp8390.rs` (14): the driver trait and its fakes; `apps/ne2kd/src/main.rs` (9): the private wrapper, `port_acquire`/`port_release`.
- `apps/atad/src/taskfile.rs` (13): the trait and its fakes; `apps/atad/src/main.rs` (8): `port_acquire`/`port_release`.
- `apps/pcid/src/main.rs` (1): one `port_acquire`.
- `kernel/src/syscall/mod.rs` (2) and `tests-integration/tests/mmio_probe.rs` (1): test names only.

Kernel-side routing of the four numbers: `kernel/src/syscall/mod.rs` (`Domain::Port` and `Domain::Mmio` routing, the syscall-table test), `kernel/src/syscall/port.rs` and `kernel/src/syscall/mmio.rs` (the `decode` arms). No caller outside this list.

**Unverified claim 3 — settled: the pool disjointness.**

- x86_64 (`arch/x86/x86_64/src/main.rs`) and x86_32 (`arch/x86/x86_32/src/main.rs`): `PORT_POOL = X86_PORT_POOL = {0x1F0–0x1F7, 0x3F6, 0x280–0x3FF, 0xCF8–0xCFF, 0xC000–0xFFFF}` (`arch/x86/x86-generic/src/port.rs`); `MMIO_POOL = &[]`. Disjoint: the `Memory` side is empty, so the claim "no device memory in `0..0x10000`" holds trivially; the port entries are pairwise disjoint (`0x1F7 < 0x280`, `0x3FF < 0xCF8`, `0xCFF < 0xC000`).
- riscv64 (`arch/riscv/riscv64/src/main.rs`): `PORT_POOL = &[]`; `MMIO_POOL = {UART0: base 0x1000_0000, len 0x100}` (`arch/riscv/riscv-generic/src/virt.rs`). Disjoint: the `Port` side is empty.

**Correction 2026-12-21, during the M3–M5 gate run:** the "pairwise disjoint" claim above is **wrong**. `0x3F6` (len 1) is contained in `0x280–0x3FF`: the check chained adjacent sorted pairs (`0x1F7 < 0x280`, `0x3FF < 0xCF8`, `0xCFF < 0xC000`) and never compared `0x3F6` against the `0x280` entry. The old `PortAuthority` tolerated the overlap — admission was `pool.iter().any(|entry| entry.contains(...))` — and atad acquired `0x3F6` on it for the life of the system. The cross-space claim stands (the x86 `Memory` side is empty). Consequence at M4: the "single pool entry" rule settled on this claim refused atad's `0x3F6` acquire on the real pool, the root filesystem never mounted and the x86_64 suite failed at `arp_slirp` with "Unknown command" for every command; the rule is amended in Decisions (revision of 2026-12-21) to first-containing-entry. The x86 pool entries are **not** pairwise disjoint, and M6 records the overlap fact in the owning architecture doc. The plan's "the M4 unit test pins the disjointness over each arch's real `IO_POOL`" cannot be realised as a pairwise-disjointness pin for the real pool; what the pins check instead — recorded at M5 — is the pool's exact contents, the space every entry names, and that every known caller span is covered by some entry (`arch/x86/x86-generic/src/pool.rs`), plus the synthetic cross-space overlap pool that pins the first-match ordering itself (`kernel/src/io_authority.rs`).

**design-review.** Loaded; the rows above record what applies. No stop-and-ask trigger fires for M0.

**Gate.**

- `cargo test -p kernel -- --test-threads=1` → `756 passed; 0 failed`; the `port_authority` module alone: `26 passed; 0 failed`, including the new test. Proves the characterisation test passes on the unchanged authority and the whole kernel suite stays green.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → `PASS m0-check exit=0 head=c47bfd80acfe seconds=146 DIRTY-TREE`. The dirty tree is the M0 edits, uncommitted at run time; the verdict belongs to head `c47bfd8` plus the working tree. Log: `target/suite-logs/m0-check.log`.

Not run at M0: the QEMU suites. M0 changes one kernel test file; no boot behaviour can change.

M0 commit: `af9addf`.

### M1 — one grant table, two instances (no ABI change)

**Edits.**

- New `kernel/src/grant_table.rs`: `GRANT_CAPACITY = 8`; the `GrantRange` trait (`Copy + PartialEq`) with the associated error consts `RANGE_BUSY`, `GRANT_TABLE_FULL`, `ACCESS_DENIED` and the two predicates `contains` (the idempotency/coverage rule) and `overlaps` (the busy rule); the generic `GrantTable<R>` with `acquire`, `release` (exact span), `revoke` and `covers`. Its own `#[cfg(test)]` module with six tests pins the table rules over a local `Span` range type.
- `kernel/src/port_authority.rs`: the private `Grant`/`GrantTable` are replaced by `GrantSpan { base: u16, end: u16 }` and its `GrantRange` impl; `PortAuthority` holds `KernelCell<GrantTable<GrantSpan>>`; `authorize_single` and `authorize_block` build a span and call `covers`. Validation, the pool check and every error code stay. Every existing test is unchanged; the tests' `GRANT_CAPACITY` now imports from `grant_table`.
- `kernel/src/mmio_authority.rs`: the same treatment with `GrantWindow { base: usize, len: usize }`; `acquire` wraps the table's `Ok(())` into `Ok(base)`, keeping the base-as-success-token answer. Every existing test is unchanged; same import move.
- `kernel/src/lib.rs`: `pub(crate) mod grant_table;`.
- `.claude/skills/design-review/references/subsystem-map.tsv`: one line for `kernel/src/grant_table.rs` — the three docs that own the invariants the table upholds, checklist section 2.

**Choices and deviations, recorded.**

- The plan names the trait's predicates `overlaps` and `contains`. Release needs an exact-span rule too; instead of a third method the trait takes `PartialEq` as a supertrait bound and `release` compares with `==` (both range types derive `PartialEq, Eq`).
- `GrantWindow::contains` is exact equality, not containment. This preserves today's MMIO idempotency exactly: re-acquiring the same window is idempotent, re-acquiring a *sub-range* of a held window inserts a second entry. The unified authority's rule is an M4 decision; M1 must not move behaviour.
- The `Span` type in `grant_table.rs`'s test module maps its three error consts to the `Mmio*` codes. The test pins that the table surfaces its impl's consts; the authorities' suites pin the real codes.
- `kernel/src/lib.rs` has no map entry and gained none: no architecture doc owns the crate root (the module list); the map maps leaves.

**Invariants the code must keep true (design-review).**

- `disk-and-blockd.md`: port grants stay exclusive across tasks (`PortRangeBusy`), pool-bounded (`PortRangeNotInPool`), idempotent for the holder, released on `PortRelease` or at task termination — `GrantTable` keeps exclusivity and capacity, `PortAuthority` keeps the pool and validation.
- `syscall-edge.md`: the syscall edge is untouched; the authorities' public surface is identical, so the `port`/`mmio` domains keep their invariants.
- `exit-status-and-ownership.md`: revocation on `Exit` and `Kill` still flows through `ForRevokingPortGrants`/`ForRevokingMmioGrants` into `GrantTable::revoke`; the lifecycle ports are unchanged.
- Checklist section 2: release routes by the same holder identity as acquire plus the exact span; no new create-one path was added, so the existing release paths still list.

**Gate.**

- `cargo test -p kernel -- --test-threads=1` → `762 passed; 0 failed` — the 756 pre-M1 tests (including all of M0) unchanged and green, plus the six new table tests. Proves the extraction moved the table without moving behaviour.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → `PASS m1-check exit=0 head=af9addf0d515 seconds=28 DIRTY-TREE`. The dirty tree is the M1 edits, uncommitted at run time. Log: `target/suite-logs/m1-check.log`.

Not run at M1: the QEMU suites. M1 is a kernel-internal refactor with no wire, boot or user-space change; the kernel unit suite is the evidence.

M1 commit: `c281da4`.

### M2 — `NoPortIo`

**Edits.**

- `kernel/src/platform/portio.rs`: `NoPortIo` — a `Default` unit struct implementing `PortIo`; all four methods panic with `this platform has no port-I/O bus`. Four `#[should_panic]` tests, one per face.
- `kernel/src/port_authority.rs`: the test `an_empty_pool_admits_no_grant_so_the_port_io_face_stays_unreached` — an empty pool refuses every acquire with `PortRangeNotInPool` and the denied task stays denied on access.
- `arch/riscv/riscv64/src/cpu.rs`: `RiscvPortIo` is gone (the struct, its `Default` and the four panicking methods), with its `PortIo`/`PortWidth` import.
- `arch/riscv/riscv64/src/main.rs`: `Platform::PortIo` names `NoPortIo`, imported from `kernel::platform::portio`. The bound `PortIo + Default + 'static` stays.
- `docs/architecture/disk-and-blockd.md`: the clause "platform/portio.rs keeps only the HAL types (`PortIo`, `PortWidth`, `PortRange`)" now names `NoPortIo` too — changed in the same commit as the code that made the enumeration incomplete.

**Deviations and choices, recorded.**

- The plan placed the unit test "pinning that riscv64's pool lists no `Port` entry" in `portio.rs`. The kernel crate cannot see an arch's pool (the dependency arrow points arch → kernel), and the arch crates run no host unit tests at the gate — each arch bin declares `test = false` in its `Cargo.toml` (checked against `arch/riscv/riscv64/Cargo.toml` and `cargo test --workspace --no-run`, which lists no arch test target). The pin splits across the places the facts can live:
  - the reachability rule — an arch that lists no `Port` entry can hold no `Port` grant, so the mediated port path never reaches the platform's `PortIo` — is pinned by the new empty-pool test in `port_authority.rs`;
  - `NoPortIo`'s honest refusal is pinned by the four `should_panic` tests in `portio.rs`;
  - the fact "riscv64's `PORT_POOL` is empty" stays a const in the bin crate; M4's `IO_POOL` disjointness test pins each arch's pool contents where the pool consts live.
- `NoPortIo`'s methods panic instead of `unreachable!()`: a reached bug must panic honestly, not hand the optimizer a UB licence. The message keeps the old riscv64 stub's honesty, minus the arch name the shared type cannot carry.

**Invariants the code must keep true (design-review).**

- `riscv64-virt.md`: the port story is unchanged — riscv64 still has no port bus; the MMIO invariant (the `MmioAcquire`/`ERROR_BIT` line) is untouched by M2 and M6 rewrites it.
- `disk-and-blockd.md`: the x86 mediated port capability is unchanged; the updated clause names `NoPortIo`.
- `boot-media-and-harness.md`, `boot-plan.md`, `syscall-edge.md`, `exit-status-and-ownership.md`: untouched by M2 — no boot medium, plan, edge or lifecycle change.
- Checklist section 1: no new dependency arrow — the kernel gains no arch dependency; riscv64 imports `NoPortIo` downward from the kernel.

**Gate.**

- `cargo test -p kernel -- --test-threads=1` → `767 passed; 0 failed` — the 762 from M1 plus the four `NoPortIo` tests and the empty-pool test.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` → `PASS m2-check exit=0 head=c281da4caff3 seconds=33 DIRTY-TREE`. Log: `target/suite-logs/m2-check.log`.
- `cargo xtask build riscv64` → the release kernel and the ROM packed without error.
- `ROSX_ARCH=riscv64 bash .claude/skills/xtask-verify/scripts/suite.sh m2-riscv64 cargo xtask test` → `PASS m2-riscv64 exit=0 head=c281da4caff3 seconds=115 DIRTY-TREE`. The log shows the workspace unit tests green (kernel 767), the three riscv64-relevant integration suites each running a real test on riscv64 — `boot_shell_and_exit_status_share_one_session` ok (boots to the shell), `mmio_acquire_answers_with_the_platforms_true_refusal` ok (riscv64's held-range refusal unchanged), `rom_is_released_once_after_the_boot_plan` ok — and the boot-test at 26 checkpoints, 0 failures, 2 skipped (the two x86 real-kernel checkpoints need x86 boot disks this run does not build). riscv64 boots to the shell with `NoPortIo` as `Platform::PortIo`. Log: `target/suite-logs/m2-riscv64.log`.

The x86 QEMU suites were not re-run at M2: no x86 code changed (the kernel change adds a new type and a test; x86 names `X86PortIo` as before). The M5 gate runs the full integration on both x86 arches.

M2 commit: `773744b`.

### M3 — the wire (`system`)

**Edits.**

- New `system/src/io.rs`: `IoSpace` (`#[repr(usize)]`, `Port = 0`, `Memory = 1`) with `from_raw`, and the out-struct `#[repr(C)] IoGrant { base: usize, space: usize }`. `system/src/lib.rs` exports it.
- `system/src/syscall_numbers.rs`: `IoAcquire = 50`, `IoRelease = 51` (renumbered from the originally confirmed 48/49 at the 2026-12-22 merge — see Decisions); `PortAcquire`/`PortRelease` (38/39) and `MmioAcquire`/`MmioRelease` (46/47) left the enum; `TryFrom` answers `Err` for all four (new test `the_split_acquire_release_numbers_stay_retired`); the round-trip test lists the two new numbers.
- `system/src/error.rs`: the ten `Port*`/`Mmio*` codes replaced by the five confirmed `Io*` codes at the maintainer-confirmed values; `from_code` decodes `0x0501–0x0505` and lets `0x0506–0x050A` fall to `Unknown`; `ALL_ERROR_CODES` is 38 entries.

**Gate.** `cargo test -p system` → `130 passed; 0 failed`. The full `cargo xtask check` cannot run between M3 and M5 by construction (the plan says so): the removed numbers break the kernel and user space until M4/M5 land in the same commit.

### M4 — kernel: the unified authority and syscall domain

**Edits.**

- New `kernel/src/platform/io.rs`: `IoSpace { Port, Memory }` and `IoRange { space, base, len }` with `new` and the crate-visible `contains`. `kernel/src/platform/mmio.rs` (`MmioRange`) and `portio.rs`'s `PortRange` deleted; `PortWidth`, `PortIo` and `NoPortIo` stay in `portio.rs`.
- `kernel/src/platform/platform.rs`: `PORT_POOL`/`MMIO_POOL` replaced by `IO_POOL: &'static [IoRange]`.
- New `kernel/src/io_authority.rs` replaces `port_authority.rs` and `mmio_authority.rs` (both deleted): `GrantTable<IoRange>` with the space-aware covers-based `contains` and the numeric space-blind `overlaps` (see Decisions); `acquire` admits the first pool entry containing the request and that entry names the space (none → `IoRangeNotInPool`; the first-match rule is the 2026-12-21 revision of decision (3) — the single-entry rule it replaced was settled on the wrong M0 disjointness claim and refused atad's `0x3F6` acquire on the real pool), `release` recovers the space from the pool through the same resolution, `authorize_single`/`authorize_block` keep the mediated port rules and refuse any grant whose space is not `Port`. The port-space bound (`PORT_SPACE = 0x10000`) and the block-word bound stay as access validation. 29 unit tests: grant, busy, not-in-pool, straddle (the gap straddle is rejected; two-entry containment is admitted by the first entry; a synthetic cross-space overlap pool pins the space ordering), table-full, busy-before-full, the covers-based idempotency, release hand-over, malformed requests, wrong-space authorization (a `Memory` grant does not authorize `PortIn`), no `ERROR_BIT` cap (a grant at `ERROR_BIT` in a `Memory` pool), revoke via the driven face, and the port-access edge cases carried over from the old suites.
- New `kernel/src/syscall/io.rs`: pure `decode`, `handle` and the `IoHost` trait; `IoAcquire` refuses a null out-pointer before touching the table, then writes the `IoGrant` through `UserMemory::write_io_grant` and answers 0. `kernel/src/syscall/mmio.rs` deleted; `syscall/port.rs` lost the `Acquire`/`Release` arms, trait methods and their test. Five unit tests over a `FakeHost` and the `FakeUserMemory` arena.
- `kernel/src/syscall/mod.rs`: `Domain::Io` routes `IoAcquire`/`IoRelease`; the domain-table test follows; the two old mmio stub-kernel tests became `io_acquire_outside_the_pool_answers_not_in_pool`, `io_release_of_a_pooled_range_nobody_holds_is_denied` (the stub pool's `0x620` range) and `io_acquire_with_a_null_out_pointer_is_invalid`.
- `kernel/src/syscall/hosts.rs`: `KernelMmioHost` and the port host's acquire/release replaced by `KernelIoHost`, which encodes the kernel `IoSpace` to the wire value at the edge.
- `kernel/src/syscall/user_memory.rs`: `UserMemory::write_io_grant` on the trait, the production adapter (a `poke`) and the fake.
- `kernel/src/ports/driven.rs`: `ForRevokingPortGrants`/`ForRevokingMmioGrants` replaced by one `ForRevokingIoGrants`; `lifecycle/mod.rs` carries one `io` port and revokes once per teardown; `lifecycle/adapters.rs::production` takes one face.
- `kernel/src/kernel.rs`: one `IoAuthority` built from `P::IO_POOL`; `PortAccess` is now `IoAccess { io, bus }`; the stub pool is two `Port` entries. The two lifecycle tests became `kill_surrenders_the_targets_io_grants` and `terminate_surrenders_the_dying_tasks_io_grants` — the revoke-on-`Kill` and revoke-on-`Exit` pins, kept.
- `kernel/src/lib.rs`: `io_authority` in, `port_authority`/`mmio_authority` out.

**Gate.** `cargo test -p kernel -- --test-threads=1` → `757 passed; 0 failed` (the old port/mmio authority and syscall suites, 45 tests, left with the code they pinned; the new authority suite brings 29 — one more after the first-match revision added the space-ordering pin — and syscall-io brings 5; the rest of the kernel is unchanged). The first run of this gate, before the revision, was `756 passed` with the single-entry rule; the rule's regression surfaced only in the x86_64 integration suite (the unit pools were all disjoint), which is why the revision and its pins are recorded above.

### M5 — user space and the arch pools

**Edits.**

- New `usrlib/src/io.rs`: `IoWindow { base, len, space }` with `acquire` (the pool names the space), the checked `acquire_port`/`acquire_memory` (release-then-`WrongSpace`), `read8/16/32`, `write8/16/32` dispatching on the space — the `Memory` path is `MmioWindow`'s volatile access, the `Port` path is `Syscall::port_in`/`port_out` at `base + offset` — and `Drop` releasing the grant. Six unit tests over the pure logic (bounds, alignment, the port-space address bound, the wire values). `usrlib/src/mmio.rs` deleted; `usrlib/src/lib.rs` exports `io`.
- `usrlib/src/error.rs`: `PortError`/`MmioError` replaced by `IoError { Denied, Invalid, NotInPool, Busy, Exhausted, WrongSpace }`; the mirror test follows. The refusal texts the integration suite pins: `I/O range not in the platform pool`, `I/O range already acquired`.
- `usrlib/src/syscall.rs`: `port_acquire`/`port_release`/`mmio_acquire`/`mmio_release` replaced by `io_acquire` (out-pointer through `system::io::IoGrant`) and `io_release`; the mediated `port_in`/`port_out`/`port_in_words`/`port_out_words` stay and answer `IoError`.
- `apps/atad`: the `Bus` trait and fakes answer `IoError`; `acquire_ports` returns the two held `IoWindow`s (primary taskfile `0x1F0` len `0x8`, alternate status `0x3F6` len `0x1`) which `main` binds for the daemon's life; the manual release on failure is gone — `Drop` releases.
- `apps/ne2kd`: `AttachedNic` carries its `IoWindow`; the PCI and ISA attaches acquire `0x20` ports and the failure paths release through `Drop`.
- `apps/pcid`: one `IoWindow::acquire_port(0xCF8, 0x8)` held in `main`.
- `apps/uartd`: `IoWindow::acquire_memory(UART0, UART0_LEN)`.
- `apps/mmio`: the probe gained optional `<base> <len>` arguments (hex or decimal, `format`'s argument pattern), uses the space-agnostic `IoWindow::acquire` and answers the granted space; default stays the UART probe range.
- Arch pools: `X86_PORT_POOL` is now five `IoRange` `Port` entries (`0x1F0` len 8, `0x3F6` len 1, `0x280` len `0x180`, `0xCF8` len 8, `0xC000` len `0x4000`) in a new ungated `arch/x86/x86-generic/src/pool.rs` module, with three host tests: every entry names `Port`, the const pins its exact contents, and every known caller span (atad `0x1F0`/`0x3F6`, ne2kd ISA `0x280`/`0x300`, pcid `0xCF8`) is covered by some entry — the coverage pin is what the `0x80`-len conversion mistake would have tripped at unit speed. The module exists ungated because the pins' first home (`port.rs`) is `#[cfg(not(test))]` in `lib.rs`: they never ran at the gate there, which is how both the short len and the false disjointness claim passed every check (friction log). `X86PortIo` stays in `port.rs`, still `cfg(not(test))`.
- Enabling change for the pins: the pool tests are the first host code to reference the `kernel` crate, and that surfaced a link conflict — the kernel's `#[global_allocator]` and `#[alloc_error_handler]` (on `MEMORY_MANAGER`/`alloc_error_handler` in `memory_manager.rs`) collide with libstd in any std binary that links the kernel (`error: the #[alloc_error_handler] in std conflicts with allocation error handler in: kernel`). A cargo feature could not carry the gate: feature unification is per workspace build, so the `test = false` arch bins' default-feature edges re-enabled it inside `cargo test --workspace` and the conflict returned. The gate that works is the target: both attributes (and the `feature(alloc_error_handler)` crate gate in `lib.rs`) now sit behind `all(not(test), target_os = "none")` — installed for every bare-metal target (all six arch target JSONs say `"os": "none"`), skipped for every hosted compilation. Verified both ways: the three arch builds are green and `nm` shows `__rust_alloc`/`__rust_alloc_error_handler` defined (T) in the x86_64 and riscv64 kernels, while `cargo test -p x86-generic` (20 passed) and the workspace test resolution compile clean. No behaviour changes for any kernel artifact: the hosted builds are test binaries that must not carry the bare-metal allocator.
- Both x86 kernels declare `IO_POOL = x86_generic::pool::X86_PORT_POOL`; riscv64 declares `IO_POOL = [Memory 0x1000_0000 len 0x100]`. The riscv64 pool is one `Memory` entry, so its disjointness is vacuous and the bin crate runs no host tests (M2's recorded fact) — the integration suites pin its behaviour through the probe. The plan's "M4 unit test pins the disjointness over each arch's real `IO_POOL`" is realised for x86 as the contents/space/coverage pins above (pairwise disjointness is false for the real pool — see the M0 correction); for riscv64 it stays behavioural, the bin crate being untestable by construction.
- `xtask/arch-rules.txt`: unchanged — no crate edge was renamed or added.

**Deviations, recorded.**

- The plan gives the `mmio` probe `acquire_memory`; the plan's own x86 success case cannot work through it: every x86 pool entry is a `Port` entry, so `acquire_memory` would answer `WrongSpace` everywhere. The probe uses the space-agnostic `acquire` and reports the space — which is what a pool probe is for.
- The plan's "an `ata`-range acquire through the probe succeeds" on x86 is unachievable as written: `atad` starts from the boot plan on both x86 arches and holds `0x1F0–0x1F7` and `0x3F6` for the system's life, so a probe of the ata range answers `I/O range already acquired` — the platform's truth, and a stronger pin of the unified table's cross-task exclusivity than the plan asked for. The integration suite now pins both facts: `the_pooled_range_held_by_a_driver_answers_busy_on_x86` (`mmio 0x1f0 0x8`: busy on x86, not-in-pool on riscv64) and the success case on an unheld pooled range, `an_unheld_pooled_range_acquires_on_x86` (`mmio 0x280 0x8`, inside the ISA NIC range no driver holds on a NIC-less machine).
- `ne2kd`'s ISA probe acquires `0x280` while it initializes a card that is not there and releases through `Drop`; the old code did the same dance with explicit `port_release`. No behaviour change, one owner fewer.

**Gate.** `cargo xtask check` → **PASS** (`m345-check-r4`, exit 0, 25 s, head `773744b`, DIRTY-TREE before the commit). Full `cargo xtask test` through the suite harness: x86_64 **PASS** (`m345-x86_64-r4`, exit 0, 275 s); x86_32 **PASS** (`m345-x86_32-r4`, exit 0, 277 s); riscv64 first run `m345-riscv64-r4` **FAIL** at `ipc_bulk::bulk_data_transfer_echo_and_limits_roundtrip` — a one-off hang: the echo service never bound and `bulk` waits for its service forever (friction log; the assessment doc rates the test Med-flaky, and nothing in the diff touches the echo-start or IPC path). Single-target rerun `m345-riscv64-r4-rerun-ipc_bulk` **PASS** (0.64 s, the test's clean time), and the full-suite rerun `m345-riscv64-r5` **PASS** (exit 0, 66 s) with all three `mmio_probe` riscv64 cases green (1.84 s). The r4 failure aborted its suite at the first failing target, so the riscv64 probe evidence is the r5 run.

M3+M4+M5 commit: `f6c42e6` — the three milestones landed as the one commit the plan requires, carrying exactly the tree the gate above ran on plus this log.

### M6 — docs

**Edits.**

- `docs/architecture/syscall-edge.md`: the `mmio` domain paragraph becomes the `io` domain paragraph — numbers 48/49, the `IoGrant { base, space }` out-struct, the null out-pointer refused before the table is consulted, the one `ForRevokingIoGrants`, and the retired 38/39/46/47 pointing at `docs/decisions/io-windows-are-granted-through-one-syscall-pair.md`; the domain file list names `io` in place of `mmio`.
- `docs/architecture/disk-and-blockd.md`: the ATA clause and the disk-architecture paragraph describe the one `IO_POOL` (`x86_generic::pool::X86_PORT_POOL` — five `Port` entries), `IoAcquire`/`IoRelease`, `IoAuthority` and the `IoRangeBusy`/`IoRangeNotInPool` refusals; the paragraph records the pool-overlap fact (`0x3F6` inside `0x280–0x3FF`) and the first-containing-entry admission rule — the fix the friction log routes here.
- `docs/architecture/riscv64-virt.md`: the MMIO invariant is now the `IoAcquire`/`IO_POOL` grant answering `{ base, space }` through an out-struct; the `ERROR_BIT` ceiling clause is gone because the base no longer rides the return value, and the pool's held-UART0 fact stays (a probe of it answers busy).
- `docs/rationale/mmio-window-volatile-access.md`: retitled "IoWindow's volatile accesses" and rewritten — the `Memory`-space pointer path beside the `Port`-space syscall path, the bounds-before-pointer invariant, the cooperative-record-not-protection-boundary statement, and the integration probe as evidence.
- `docs/decisions/io-windows-are-granted-through-one-syscall-pair.md`: the admission clause corrected from "the one pool entry that contains" (drafted on the wrong disjointness claim) to the shipped first-match rule, and the cross-space invariant bullet now names where the pins run.
- `docs/decisions/rom-map-assumes-flat-address-space.md`: its pointer follows `MmioAcquire` → `IoAcquire` (the out-struct writes the base directly).
- `AGENTS.md`: the block-device invariant line now reads "I/O windows — port or memory — are won through `IoAcquire` over the one `IO_POOL` whose entry names the space".
- `docs/todo/shared-16550-driver.md`: the trigger has landed — the todo now states `IoWindow` exists and COM1/UART0 as the two windows to share. `docs/todo/grant-table-covers-duplicates-grant-covers.md` deleted: M1's `GrantTable` rewrite removed the duplication it named (`GrantTable::covers` calls the range's own predicate; there is no second inline span test left).

**Gate.** `cargo xtask check` → **PASS** (`m6-check`, exit 0, 27 s, head `f6c42e6`, DIRTY-TREE before the commit — the M6 edits); the M6 pre-commit hook re-ran the same gate green at commit time.

**`unsafe` counts.** Unchanged, baseline untouched: usrlib 68, kernel 380 (`xtask/style-baseline.txt`, identical before and after the branch). The two new tokens in `usrlib/src/io.rs` (`read_register`/`write_register`) replace the two the deleted `usrlib/src/mmio.rs` carried; no rise, so no decision record is needed.

M6 commit: `c1fabf6`.

### Review fixes — 2026-12-21

Three required review comments on PR #240, applied in one commit:

1. **`IoWindow::drop` semantics (`usrlib/src/io.rs` review).** The kernel keeps no reference count: two windows over one span share one grant (the covering acquire is idempotent), the first drop revokes it under the survivor, and a sub-span window's release is denied — `Drop` cannot surface the answer. Chosen fix per the comment's options: state the rule and pin the behaviours, not reference-count. `docs/architecture/syscall-edge.md` now states the one-window-per-(task, span) rule and the exact-span release; two new kernel tests pin the consequences — `two_windows_over_one_span_share_the_grant_and_the_first_release_ends_both` (shared grant, first release ends both accesses, second release denied) and `a_subspan_acquire_adds_no_entry_so_the_span_release_still_works` (sub-span acquire adds no entry, its release is denied, the full-span release still works). The mechanisms underneath were already pinned (`acquire_by_the_holder_is_idempotent_for_covered_subranges`, `release_of_a_partial_or_foreign_span_is_denied`); the composite user-visible sequences were not.
2. **Stale disjointness line (`plans/unified-io-windows-impl.md:45`).** Deleted; the correction block above it now ends with what the pins check instead (contents, space, caller coverage at `pool.rs`; the first-match ordering pin at `io_authority.rs`).
3. **Missing M6 section and commit lines.** Added above: the M6 section with the docs list, the `m6-check` gate, the `unsafe`-count result, and the two commit lines (`f6c42e6` at the end of M5, `c1fabf6` at the end of M6).

**Gate.** `cargo test -p kernel -- --test-threads=1` → 759 passed; 0 failed (757 plus the two new tests). `cargo xtask check` → **PASS** (`review-check`, exit 0, 28 s, head `9c2ac32`, DIRTY-TREE before the commit — the review fixes). No production code changed; the kernel change is two tests.

**Re-verified head.** The review commit touches `kernel/`, which invalidates the `v-verify-r2` verdict for the new head, so the full verify ran again: **`review-verify` PASS, exit 0, head `e9610ad`, 569 s** — gate, build, integration on x86_64, x86_32 and riscv64, and boot-test (26 checkpoints, 0 failures, 0 skipped), 366 green `test result: ok` lines and no failures. This is the merge evidence for the review-fixed head.

## V — merge evidence

`cargo xtask verify` through the suite harness on the final head. First run `v-verify` (head `c1fabf6`) **FAIL** at `fat_partition_flow::fat_partition_mounts_by_autodetection_and_survives_reboot` in the x86_64 stage — a one-off slow reboot: 60 s without `rose>` after the reboot mark with the kernel idling (`HLT=1`, clean registers); the assessment doc rates the test Med and records one historic timeout; the single-target rerun `v-verify-rerun-fat_partition_flow-x86_64` passed in 10 s. Because the abort left the x86_32 and boot-test stages unrun on the final head, the full verify ran once more: **`v-verify-r2` PASS, exit 0, head `c1fabf6`, 564 s** — gate, build, integration on x86_64, x86_32 and riscv64, and boot-test (26 checkpoints, 0 failures, 0 skipped), 366 green `test result: ok` lines and no failures anywhere in the log. This is the merge evidence for the PR.

## Merge resolution — 2026-12-22

`origin/main` moved four commits past the branch base (`ca6f913`): #237 (riscv64 help sweep), #238 (class-based IPC service registry), #239 (`init.cfg` boot — deletes `system`'s `boot_plan`), #241 (release assets). Merging it into the branch conflicted in seven files; each resolution:

- **`system/src/syscall_numbers.rs`** — the wire collision. #238 took `48`/`49` for `IpcListClasses`/`IpcListServices`; this branch held the maintainer-confirmed `48`/`49` for `IoAcquire`/`IoRelease`. The maintainer yielded the lower pair: `IoAcquire = 50`, `IoRelease = 51` (Decisions, 2026-12-22). The enum, `TryFrom` and the round-trip test now carry `IpcListClasses = 48`, `IpcListServices = 49`, `IoAcquire = 50`, `IoRelease = 51`; 38/39/46/47 stay retired.
- **`system/src/error.rs`** — only the `ALL_ERROR_CODES` count conflicted (ours 38, main 44). The enums merged cleanly: our five `0x05xx` `Io*` codes and #238's new `IpcInvalidName = 0x010D` coexist (different bands, no collision). The merged enum has 39 variants, so the count is 39.
- **`usrlib/src/syscall.rs`** — the import block: keep our `IoError`, add #238's `IpcRegistryError`, drop the `PortError`/`MmioError` this branch removed.
- **`kernel/src/lifecycle/adapters.rs`** — the production `production()` merged cleanly (our single `io` port plus #238's new `GroupServiceReleaser` inside `GroupReleaser`). The test module did not: #238's new tests were written against the old two-field `LifecyclePorts` (`ports`/`mmio`) and the two-arg `production()`. Reconciled to our shape — the `IoAuthority` import replaces the `PortAuthority`/`MmioAuthority` ones, the inline stub's `ports:`/`mmio:` fields become one `io: ... ForRevokingIoGrants`, and the two-arg `production(PortAuthority, MmioAuthority)` call becomes `production(IoAuthority::new(&[]))`.
- **`AGENTS.md`** — main's new boot-plan invariant line (#239's `init.cfg`) plus our block-device `IoAcquire` line; both kept.
- **`docs/architecture/syscall-edge.md`** — kept #238's `IpcListClasses`/`IpcListServices` paragraph (48/49), kept our `IoAcquire`/`IoRelease` paragraph (renumbered to 50/51) and the one-window-per-span paragraph, dropped main's obsolete `MmioAcquire`/`MmioRelease` paragraph (this branch removes the mmio domain).
- **`docs/architecture/disk-and-blockd.md`** — the single conflicted paragraph: both sides shared the block-family/presence/curation tail byte-for-byte (from the base); only the io-grant sentence differed, and ours is the current one (`IO_POOL`/`IoAcquire`/`IoAuthority`/first-match). Kept ours.

`boot_plan`'s 21 tests are gone with #239's module removal (this branch never touched them, so the merge follows main); the `system` suite is now 109 (main's 108 plus this branch's retired-number test). The reconciled tree compiles clean and green: `cargo test -p system` 109, `-p kernel` 778, `-p usrlib` 82, all 0 failed.

**Re-verified head.** The merge touches `system`, `kernel` and `usrlib`, invalidating the `review-verify` verdict for the new head; the full verify ran on the merge head: **`merge-verify` PASS, exit 0, head `c2bb35e`, 614 s** — gate, build, integration on x86_64, x86_32 and riscv64, and boot-test (26 checkpoints, 0 failures, 0 skipped), 369 green `test result: ok` lines (three more than the pre-merge run: #238's and #239's new tests) and no failures. This is the merge evidence for the PR.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the impl log header stated Base main@63ca205 while the plan and resume.sh record main@ca6f913; corrected in the M0 commit | PLAN-DEFECT | one git check; negligible
M1 | the first commit attempt failed check-style: the new kernel/src/grant_table.rs lacked its final newline; the pre-commit gate caught it and one append fixed it | ENV-TRAP | 1 round; the gate worked as designed
M4 | the `0x280–0x3FF` pool entry converted to len `0x80` instead of `0x180`; `arp_watch_decodes_injected_frame` failed on x86_64 because the ISA NE2000 at `0x300` fell outside the pool and ne2kd never attached; fixed the len and added `the_x86_pool_pins_its_exact_contents` so the conversion is pinned at the const's home | UNGUARDED | 1 suite round (~8 min); the pins credited with this fix never ran at all — `port.rs` is `#[cfg(not(test))]` (next entry)
M4 | the M0 "pairwise disjoint" pool claim was wrong: `0x3F6` is contained in `0x280–0x3FF`, and the check compared adjacent sorted pairs (`0x1F7 < 0x280`, `0x3FF < 0xCF8`, `0xCFF < 0xC000`) without ever comparing `0x3F6` against the `0x280` entry; the single-entry rule built on the claim refused atad's `0x3F6` acquire, the root filesystem never mounted, and the x86_64 suite failed at `arp_slirp` with "Unknown command" for every command; `space_of` now admits the first containing entry as the old `.any(contains)` did, the M0 record is corrected in place, and the rule is amended in Decisions | MISSING-FACT | 2 suite rounds (~10 min); M6 records the overlap fact in the owning architecture doc
M4 | the pool pins sat in `port.rs`, which `lib.rs` marks `#[cfg(not(test))`: they never ran at the gate, which is how both the `0x80` len bug and the false disjointness claim passed every check; the pins moved to an ungated `pool.rs` (x86-generic now runs 20 host tests), and the first host reference to the `kernel` crate surfaced the `global_allocator`/`alloc_error_handler` vs libstd link conflict — a cargo feature could not carry the gate (workspace unification re-enables it through the `test = false` arch bins' default-feature edges), so both attributes are gated on `target_os = "none"` instead | UNGUARDED | 2 suite rounds + 1 failed check round; the gate now runs the pins it claims to run
M5 | riscv64 `ipc_bulk::bulk_data_transfer_echo_and_limits_roundtrip` hung with an empty output tail: `/srv/echo &` never bound (start_service ignores a failed start) and `bulk`'s `connect_to_echo` loops forever until the service answers — the assessment doc rates this test Med flaky and nothing in the diff touches the echo-start or IPC path; the single-target rerun passed in 0.64 s, the test's clean time (its x86_64 twin runs in 2.04 s) | TASK | 1 suite round + 1 rerun; the r4 failure aborted the suite at the first failing target, so the riscv64 `mmio_probe` cases only count from the r5 full-suite rerun
V | the first `cargo xtask verify` on the final head failed at `fat_partition_flow::fat_partition_mounts_by_autodetection_and_survives_reboot` (x86_64 stage): 60 s without `rose>` after the reboot mark, the QEMU dump showing the kernel idling (`HLT=1`, clean CPL=0 registers) — the assessment doc rates the test Med and records one historic 75 s timeout; the single-target rerun passed in 10 s, the test's clean time | TASK | 1 verify round + 1 rerun; the abort left the x86_32 and boot-test stages of verify unrun on the final head, so the full verify was rerun once (`v-verify-r2`) rather than citing an incomplete head
