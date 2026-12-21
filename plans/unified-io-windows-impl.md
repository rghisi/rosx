# Unified I/O windows — implementation evidence log

Parent document: `plans/unified-io-windows.md`. Base: `main@ca6f913`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- 2026-12-20: the maintainer approved the M3 wire values: `IoAcquire = 48`, `IoRelease = 49` (38/39/46/47 retired), `IoSpace` as `Port = 0` and `Memory = 1`, and the out-struct `#[repr(C)] IoGrant { base: usize, space: usize }`. The five `Io*` error code values stay open until M3 and are confirmed then.
- 2026-12-21: design-review for M0. `docs-for.sh` on the changed tree lists `docs/architecture/disk-and-blockd.md` (its `PortAuthority` claims — exclusive across tasks, pool-bounded, idempotent for the holder, released on `PortRelease` or at task termination — stay true: M0 adds one test, no behaviour) and checklist section `2. Ownership and routing` plus `always` (answer the seven review questions before the PR opens). No stop-and-ask trigger fires. Rules the test must keep true: test code follows the production rules (no comments, no `#[allow]`, final newline); no new `unsafe`; the test names no lower-layer concrete type beyond the module's own `PortAuthority`.
- 2026-12-21: the impl log header said `Base: main@63ca205`, a stale ancestor of the real base. The plan and `resume.sh` both record `main@ca6f913`; the header now says so.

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

The M4 unit test pins the disjointness over each arch's real `IO_POOL`.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the impl log header stated Base main@63ca205 while the plan and resume.sh record main@ca6f913; corrected in the M0 commit | PLAN-DEFECT | one git check; negligible
M1 | the first commit attempt failed check-style: the new kernel/src/grant_table.rs lacked its final newline; the pre-commit gate caught it and one append fixed it | ENV-TRAP | 1 round; the gate worked as designed
