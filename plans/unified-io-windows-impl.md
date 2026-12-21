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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
