# Four syscall arguments — implementation evidence log

Parent document: `plans/syscall-four-arguments.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Execution base.** The plan was written against `main@1f6812f`; execution starts at merge `b1d7a85` of `origin/main@1d95752` (#243 merged 2026-12-23). Both **Unverified:** items are settled below at this head.
- **#243's names (settled from the merged `kernel/src/syscall/user_memory.rs`).** `UserMemory` carries `copy_in(&self, at, &mut [u8])`, `copy_out` and `validate_span`; the error type is `UserMemError` with the single variant `InvalidAddress`, whose `to_reg` answers `ErrorCode::UserPointerInvalid` (0x0A01). **`UserTextNotUtf8` does not exist** — #243 chose lossy replacement for `Print` instead of a UTF-8 error. The plan's design-table row "not UTF-8 → #243's `UserTextNotUtf8`" is superseded by the plan's own fallback clause: the edge answers the existing wire code `IpcInvalidName` (0x010D) for a name it cannot decode. No `system/` change, as the plan requires.
- **Merge order (settled).** #238 (`ce77c9f`), #240 (`e37263c`) and #242 (`61e4363`) all merged before this execution. Consequences: `ipc_list_services` exists and takes a boxed class cell, so M2 converts it to `(class_ptr, class_len, buf_ptr, buf_len)`; `usrlib/src/stdio.rs` carries one `raw_syscall` site more than the plan counted (the plan's 41 in `usrlib/src/syscall.rs` still holds; total sites: 41 + `runtime.rs` 1 + `handle.rs` 1 + `stdio.rs` 1 + `apps/waitset` 3). Production `take_boxed` callers: `Connect`, `Bind`, `ListServices` (`kernel/src/syscall/ipc.rs`) and `LoadElf` (`kernel/src/syscall/process.rs`); `kernel_box` callers: four, all in `usrlib/src/syscall.rs`.
- **Name rules follow #238 (the plan's fallback clause fires).** #238 already defines the service-name rules: `MAX_SERVICE_NAME_BYTES = 32` in `kernel/src/ipc/ipc_manager.rs`, `class/instance` syntax checked at `bind` answering `IpcInvalidName`, and `connect` of an invalid name answering `ServerNotFound` naturally. So M2 copies the name into a bounded 32-byte stack buffer — not the plan's new 64-byte constant — and answers `IpcInvalidName` for a name over the cap or not UTF-8, both before the manager; a bad pointer answers `UserPointerInvalid`. The empty name passes through to the manager: the plan's rationale for an edge rule ("`bind_service("")` would register the empty name as a real service") is false against merged #238, whose manager already refuses an empty name with `IpcInvalidName`; passing through keeps validation in one place and preserves #238's connect/bind asymmetry. M2 lifts the cap constant so the edge and the manager share one bound (make `ipc_manager`'s constant `pub(crate)`) — one piece of code decides the bound — and updates `docs/decisions/ipc-service-name-cap.md` as the plan says.
- **A3 slot (M1 deviation).** The plan says `const A3: usize = 13`, but `arch/riscv/riscv64/src/trap.S` stores `a3` at offset 88 → slot **11**: the frame lays a0..a7 over slots 8..15, which the existing `A0 = 8`, `A2 = 10` and `A7 = 15` confirm. Slot 13 is `a5`. M1 uses 11.
- **`_arg4` in M1 (M1 deviation).** `process::decode` takes the fourth argument but reads nothing until M3, and the kernel builds with warnings as errors, so the parameter is named `_arg4` in M1 and renames to `arg4` in M3 when `LoadElf` reads it.
- **New `unsafe` lines at M3 (`new-unsafe.sh --block origin/main`; net counts still fall — kernel 376→375, usrlib 68→67, both ratcheted down with `--update-baseline`):**
  - `arch/x86/x86_32/src/cpu.rs:104` — the pre-existing `unsafe extern "C" fn syscall_handler`; M1 extended its signature with the fourth argument, so the line reads as added. No new unsafe semantics.
  - `arch/x86/x86_64/src/cpu.rs:158` — the same pre-existing `unsafe extern "C" fn syscall_handler`, same M1 signature change. No new unsafe semantics.
  - `kernel/src/syscall/user_memory.rs:167` — `read_image` borrows the `LoadElf` image with `slice::from_raw_parts` after `validate_range`, replacing `take_boxed`'s read-and-free block; the caller is parked in the syscall, so the borrow is stable (`docs/decisions/elf-image-is-borrowed-at-load.md`). One unsafe block in; the kernel count drops by one because the diff removes two kernel blocks — `take_boxed`'s `free_owned` and the fake's `ptr::read` — and adds this one; usrlib's drop is `kernel_box`'s `cell.write`.

## Milestones

### M0 — pin the behaviour

Edits (test code only; production code unchanged):

- `kernel/src/syscall/process.rs`: the test `FakeHost` gains an `elfs` recorder so `load_elf` records the exact image bytes; five new tests — `load_elf_hands_the_host_the_exact_elf_bytes` (byte-exact image reaches the host), `load_elf_answers_the_length_limit_before_the_null_or_empty_check` (null pointer with an over-limit length answers `ElfArgumentLimitExceeded`, pinning the limit check first), `load_elf_answers_malformed_for_an_empty_blob_at_a_valid_pointer` (the empty half of the null-or-empty check, without consulting the pointer), `load_elf_runs_the_blob_validator_before_the_first_argument` (a double terminator answers `ElfArgumentBlobMalformed` even though `first_argument` would yield `"ab"`), `load_elf_answers_malformed_when_the_first_argument_is_not_utf8` (the `first_argument` rejection path). Together with the existing tests, the full check order is pinned: take-the-box, length limit, null or empty, `validate_arguments_blob`, first argument.
- `kernel/src/syscall/ipc.rs`: `the_exact_name_bytes_reach_connect_and_bind` — a multi-byte UTF-8 name reaches `connect`/`bind` byte for byte (the existing test pins `"vfs"`).

Gate:

- `cargo test -p kernel -- --test-threads=1` — 830 passed, 0 failed; the six new tests pass by name.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=b1d7a8555d44 seconds=139 DIRTY-TREE`. DIRTY-TREE because the tests were uncommitted at run time; the gate result stands for the tree it ran on, and the same tree is what the commit carries.
- Clean-head re-run on the committed tree: `PASS m0-check-clean exit=0 head=72c1072ecc07 seconds=25`. M0 commit: `72c1072`.

What it proves: every behaviour the plan's "Today" section names — the zero-cell answers, the LoadElf check order, the bytes that reach `connect`/`bind`/`load_elf` — is pinned by a test that fails on the wrong change, so M2 and M3 cannot alter the pinned behaviour silently.

Design review (`docs-for.sh` on this tree): `docs/architecture/syscall-edge.md`, checklist §1 and §5; no stop-and-ask trigger fires.

- §1 test scaffolding: every M0 addition lives in the existing `#[cfg(test)]` modules; no new production item, no new dependency, no new lower-layer type.
- §5 wire: M0 changes no wire and no register contract; the contract changes land in M1/M3 under the plan's maintainer approval, and `system/` and `protocol/*` stay untouched for the whole plan.
- `syscall-edge.md` invariant "`handle_syscall` only routes; `decode` is pure": M1 must keep it — the fourth argument enters through `decode`'s signature only, and M2/M3's copy-and-validate stays in `handle` behind the `UserMemory` trait.

Review questions, M0 scope:

1. Document claims vs code: M0 changes no production code; `syscall-edge.md` still describes the `take_boxed` behaviour truthfully — M3 updates it when that behaviour goes.
2. Lower-layer types named: none new; the tests name only the kernel's own traits and fakes.
3. Wrong-route release path: none added; M3 deletes the in-kernel free path (`take_boxed`) and hands ownership of the buffers back to user space.
4. Create-one/release-one cost: unchanged — no production change.
5. `system`/`protocol/*` additions: none.
6. Old numbers: the plan's call-site counts re-checked at this head — 41 `raw_syscall(` in `usrlib/src/syscall.rs` holds; `stdio.rs` adds one site; recorded under Decisions taken.
7. x86_32 cost: none in M0 (test-only); M1's cost is measured at V, as the plan says.

Not run at M0: the QEMU integration suites — M0 changes no production code, and the plan scopes its integration runs to M1 onward.

### M1 — carry a fourth argument

Edits:

- One `raw_syscall(num, a1, a2, a3, a4)` per port, not a second function — a second `asm!` block would raise the `unsafe` baseline, and M1 adds no `unsafe`: `in("edi")` on x86_32, `in("r10")` on x86_64 (`syscall` overwrites `rcx`; `r10` and `r8` are already saved and restored by the entry stub), `in("a3")` on riscv64.
- 47 `raw_syscall` call sites pass `0`: 41 in `usrlib/src/syscall.rs`, 1 each in `runtime.rs`, `handle.rs` and `stdio.rs`, 3 in `apps/waitset/src/main.rs`.
- Entry paths: x86_32 `int80_handler` pushes `edi` as the fifth cdecl argument and discards 20 bytes after the call (`add esp, 20`; the saved frame already carries `edi`); x86_64 `syscall.S` does `mov r8, r10` before the other moves; riscv64 `trap_dispatch` passes `frame.get(TrapFrame::A3)` (slot 11, see Decisions taken).
- `handle_syscall(num, arg1, arg2, arg3, arg4)`; the fourth argument reaches only `process::decode`, the other domains keep `decode(num, a1, a2, a3)`. 42 `handle_syscall` test call sites and 8 `process::decode` test call sites updated.
- Docs in the same commit: `docs/architecture/syscall-edge.md` (the Design paragraph), `docs/architecture/riscv64-virt.md` (arguments `a0..a3`), `docs/rationale/x86_32-int80-entry.md` (the calling-convention line).

Gate:

- `cargo test -p kernel -- --test-threads=1` — 830 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` — `PASS m1-check exit=0 head=e279352b98ab seconds=44 DIRTY-TREE` (dirty: the edits were uncommitted at run time).
- `bash .claude/skills/xtask-verify/scripts/suite.sh m1-test-x86_64 cargo xtask test` — `PASS m1-test-x86_64 exit=0 head=e279352b98ab seconds=354`; the log shows 2710 tests passed, 0 failed; boot-test 26 checkpoints, 0 failures, 2 skipped (the real-kernel-boot cases need a pre-built boot disk).
- x86_32 first run (`ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m1-test-x86_32 cargo xtask test`): `FAIL m1-test-x86_32 exit=101 head=e279352b98ab seconds=226` — `slices_are_first_class_devices_on_a_partitioned_disk` timed out waiting for the prompt; a catalogued `partitioned_hdd_flow` flake (`plans/integration-flakiness-assessment-2026-11-20.md`). Single-target rerun per the `xtask-verify` rule: `PASS m1-test-x86_32-rerun-partitioned_hdd_flow-x86_32 exit=0 seconds=10`. Full-suite rerun (`ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m1-test-x86_32b cargo xtask test`): `PASS m1-test-x86_32b exit=0 head=e279352b98ab seconds=303`; the log shows 2710 tests passed, 0 failed; boot-test 26 checkpoints, 0 failures, 2 skipped.
- riscv64: `cargo xtask build riscv64` green (user ELFs, ROM and kernel); `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 bash .claude/skills/xtask-verify/scripts/suite.sh m1-test-riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1` — `PASS m1-test-riscv64 exit=0 head=e279352b98ab seconds=31`; 172 tests passed, 0 failed (the disk and NIC cases state a skip reason and skip, per the riscv platform guards).

What it proves: the fourth argument rides all three entry paths into `handle_syscall` with zero behaviour change — no syscall reads `a4` yet — and the whole integration suite boots to the shell on x86_64, x86_32 and riscv64 with the new entry code. The x86_32 first-run failure is the catalogued partitioned-disk flake, not the ABI change: the same kernel passes the full suite on rerun, and the failing case passes in 10 s alone.

- Clean-head gate re-run: `PASS m1-check-clean exit=0 head=60f980b8b183 seconds=28`. M1 commit: `60f980b`.

### M2 — `Connect` and `Bind` take `(ptr, len)`

Edits:

- Kernel edge (`kernel/src/syscall/ipc.rs`): `Connect`/`Bind` carry `name_len`; `ListServices` converts to `(class_ptr, class_len, buf_ptr, buf_len)` per the plan's #238-merged clause, so `ipc::decode` reads the fourth argument. All three copy the name through `copy_in` into a bounded `[u8; MAX_SERVICE_NAME_BYTES]` stack buffer and validate UTF-8 on the copy: over-cap or non-UTF-8 answers `IpcInvalidName` before any host call, a bad pointer surfaces `UserPointerInvalid` from the adapter, and the empty name passes through to the manager (Decisions taken). `ipc::decode` gains the fifth parameter; the other domains keep `decode(num, a1, a2, a3)` and `handle_syscall` routes `arg4` to the ipc domain as well.
- One bound: `MAX_SERVICE_NAME_BYTES` in `kernel/src/ipc/ipc_manager.rs` becomes `pub(crate)`; the edge imports it instead of declaring a second constant.
- usrlib (`usrlib/src/syscall.rs`): `ipc_connect`, `ipc_bind` and `ipc_list_services` pass the name bytes and lengths straight through — no `kernel_box`, no null-cell branch. `kernel_box` now has exactly one caller left, `load_with_args` (M3 deletes it).
- Tests: one per settled-table row — exact multi-byte UTF-8 name reaches connect/bind; the longest allowed name (32, inclusive) reaches the manager; over-cap refused before the manager for both connect and bind; non-UTF-8 refused before both; null pointer with a length answers `UserPointerInvalid`; empty name reaches the manager, which refuses it. `ListServices`: class decode, over-cap class refused before the buffer-limit check, non-UTF-8 class, null class pointer, empty class reaches the host. The M0 pinning test in `ipc_manager.rs` re-points to the new semantics: a null-pointer bind never reaches the real manager and registers nothing (`UserPointerInvalid` at the edge); the empty-name refusal is the manager's own and is already pinned by `names_without_class_instance_syntax_are_refused` — the edge test cannot reach `KernelIpcHost` in a unit run because `caller_group()` needs kernel state the unit harness does not initialize.
- Docs: `docs/architecture/syscall-edge.md` — three stale claims fixed (the fourth-argument routing now names `process` *and* `ipc`; the `ListServices` zero-class-cell sentence becomes the `(ptr, len)` rule; the `take_boxed` paragraph keeps only the `LoadElf` rider until M3). `docs/decisions/ipc-service-name-cap.md` rewritten `status: decided`: the cap is #238's 32 bytes, one shared bound, `IpcInvalidName` at the edge, empty name to the manager — the file's own revisit trigger fired.

Gate:

- `cargo test -p kernel -- --test-threads=1` — 836 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` — first run `FAIL` on a missing final newline in the rewritten decision record, fixed at the cause; re-run `PASS m2-check exit=0 head=6dd3c7f28b08 seconds=44 DIRTY-TREE`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh m2-test-x86_64 cargo xtask test` — `PASS m2-test-x86_64 exit=0 head=6dd3c7f28b08 seconds=305`; 2716 tests passed, 0 failed; boot-test 26 checkpoints, 0 failures, 2 skipped.
- x86_32 first run (`ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m2-test-x86_32 cargo xtask test`): `FAIL m2-test-x86_32 exit=101 head=6dd3c7f28b08 seconds=189` — `fat_partition_mounts_by_autodetection_and_survives_reboot` timed out waiting for the prompt; the catalog records `fat_partition_flow` timing out once before (`plans/integration-flakiness-assessment-2026-11-20.md`, risk Med, "Keep"). Single-target rerun: `PASS m2-test-x86_32-rerun-fat_partition_flow-x86_32 exit=0 seconds=10`. Full-suite rerun (`ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m2-test-x86_32b cargo xtask test`): `PASS m2-test-x86_32b exit=0 head=6dd3c7f28b08 seconds=317`; 2716 tests passed, 0 failed; boot-test 26 checkpoints, 0 failures, 2 skipped.
- riscv64: `cargo xtask build riscv64` green; `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 bash .claude/skills/xtask-verify/scripts/suite.sh m2-test-riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1` — `PASS m2-test-riscv64 exit=0 head=6dd3c7f28b08 seconds=30`; 172 tests passed, 0 failed.

What it proves: a service name now travels as raw bytes on both sides of the wire — the kernel allocates no cell for it, the edge owns the cap and the UTF-8 gate with the manager's own bound, and every daemon on all three ports still binds and connects through the new path (the boot plan binds `ne2k`, `atad`, `blockd`, `pcid`, `inputd`, `tcp`, `ip` over it before the shell appears). The two x86_32 first-run failures of this PR (`partitioned_hdd_flow` at M1, `fat_partition_flow` here) are both catalogued ATA-flow flakes with the same prompt-timeout signature; both passed on single-target rerun and on the full-suite rerun.

- Clean-head gate re-run: `PASS m2-check-clean exit=0 head=0475ea6467cd seconds=26`. M2 commit: `0475ea6`.

### M3 — `LoadElf` takes four registers; the boxes are deleted

Edits:

- Wire: `LoadElf` is `(elf_ptr, elf_len, args_ptr, args_len)` — `arg1`..`arg4` all in use, the plan's first reader of `a4` (the blob length). `decode` keeps the `elf_ptr == 0` → `u64::MAX` answer; the blob checks and their order are unchanged. `process::decode`'s `_arg4` renames to `arg4` per the M1 decision.
- `UserMemory::read_image(at, len) -> Result<&[u8], UserMemError>` replaces `take_boxed`: `validate_range` first (null, overflow), then a borrow — the one borrow of user memory that survives #243, stable because the caller is parked in the syscall (`docs/decisions/elf-image-is-borrowed-at-load.md`, now `decided`). The handler borrows the image where the box used to be taken; a refused pointer answers `UserPointerInvalid` through the adapter's own `to_reg`.
- Deleted: `take_boxed` (trait, adapter, fake, counter, its two tests), `kernel_box` (usrlib — its `Layout` import and the null-cell branch go with it), `docs/todo/retire-take-boxed-kernel-box.md`. `load_with_args` passes the image bytes straight through: no `Alloc` syscall, no cell, no kernel-side free at the edge.
- Tests: the six LoadElf handler tests re-pointed to `(elf_ptr, elf_len, blob_ptr, blob_len)` with the image as real bytes in the fake arena; `load_elf_takes_the_box_before_the_blob_checks` becomes `load_elf_borrows_the_image_before_the_blob_checks`; the zero-cell test becomes the empty-image test (`elf_ptr 0, elf_len 0` reaches the host, which rejects `TooSmall` — decode intercepts a null pointer before `handle`); one new test pins the adapter refusal (`UserPointerInvalid` before the host for an image the adapter rejects). The fake's `take_boxed` readers in `the_fake_reads_back_what_it_recorded_writing` and the io acquire test compare recorded bytes instead — no new `unsafe` in test code.
- Unsafe: `read_image`'s `from_raw_parts` replaces `take_boxed`'s `free_owned` — kernel 376→375, usrlib 68→67, both baselines ratcheted down with `cargo xtask check-style --update-baseline`; the three added lines are recorded under Decisions taken and `new-unsafe.sh --check` passes. The `read_image` impl carries no doc comment: the style scanner's item-extent walk stops at the first top-level comma, so a `Result<A, B>` return type reads as ending before the `unsafe` block and the comment would count as an offending line; the doc is a permission, not a duty, and the rationale lives in `syscall-edge.md` and the decision record.
- Docs: `syscall-edge.md` (the `take_boxed` exception clause and the zero-cell invariant are gone; `read_image` named as the one borrow; the fourth-argument routing names `process` for real), `docs/rationale/user-memory-access.md` (the copies invariant keeps its one named exception; the boxed-cell bullet becomes the `(ptr, len)` rule), `docs/rationale/kernel-slab-heap.md` (the handler-free clause becomes the retirement note), `design-review-checklist.md`'s historical example rephrased so the plan's grep gate prints nothing.

Gate:

- `cargo test -p kernel -- --test-threads=1` — 836 passed, 0 failed.
- Plan's deletion grep: `grep -rn "kernel_box\|take_boxed" kernel usrlib apps docs/architecture docs/rationale` — prints nothing.
- `cargo xtask check-style --update-baseline` — kernel 376→375, usrlib 68→67, both ratcheted down; `new-unsafe.sh --check plans/syscall-four-arguments-impl.md origin/main` — every added-unsafe file named.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check` — `PASS m3-check exit=0 head=17d8b47cee6a seconds=44 DIRTY-TREE`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh m3-test-x86_64 cargo xtask test` — `PASS m3-test-x86_64 exit=0 head=17d8b47cee6a seconds=313`; 2716 tests passed, 0 failed; boot-test 26 checkpoints, 0 failures, 2 skipped.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m3-test-x86_32 cargo xtask test` — `PASS m3-test-x86_32 exit=0 head=17d8b47cee6a seconds=306`; 2716 tests passed, 0 failed; boot-test 26 checkpoints, 0 failures, 2 skipped. First run, no flake.
- riscv64: `cargo xtask build riscv64` green; `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 bash .claude/skills/xtask-verify/scripts/suite.sh m3-test-riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1` — `PASS m3-test-riscv64 exit=0 head=17d8b47cee6a seconds=31`; 172 tests passed, 0 failed.

What it proves: `LoadElf` reads `a4` — the blob length — the second reader of the fourth argument after M2's `ListServices`, and every app launch on all three ports now passes its image as borrowed `(ptr, len)` bytes plus the blob length in `a4` — the suites launch every app through the new wire (shell, `init` spawning the daemons, the IPC and ELF-launch cases). The kernel allocates no cell for an image and frees nothing at the edge: `kernel_box` and `take_boxed` are gone from the tree, the `unsafe` counts fell on both crates, and the borrowed image is stable because the caller is parked in the syscall until the loader copies segments into program memory.

- Clean-head gate re-run: `PASS m3-check-clean exit=0 head=44dcc12788b7 seconds=25`. M3 commit: `44dcc12`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

- First `verify` attempt: `FAIL v-verify exit=101 head=062bcbb38bbc seconds=226` — `slices_are_first_class_devices_on_a_partitioned_disk` timed out waiting for the prompt on **x86_64** (64-bit register dump); the catalogued `partitioned_hdd_flow` flake again, this time on the other arch. Single-target rerun: `PASS v-verify-rerun-partitioned_hdd_flow-x86_64 exit=0 head=062bcbb38bbc seconds=9`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh v-verify-b cargo xtask verify` — `PASS v-verify-b exit=0 head=062bcbb38bbc seconds=649`, clean head, no dirty marker; the log ends `==> verify: gate, build, integration on every arch, and boot-test all green` with boot-test 26 checkpoints, 0 failures, 0 skipped (the real boot disk exists here).
- riscv64 (verify does not cover it): `cargo xtask build riscv64` green; `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=<abs>/target/rosx-riscv64/release/riscv64 bash .claude/skills/xtask-verify/scripts/suite.sh v-test-riscv64 cargo test --no-fail-fast -p tests-integration -- --test-threads=1` — `PASS v-test-riscv64 exit=0 head=062bcbb38bbc seconds=31`; 172 tests passed, 0 failed.

x86_32 size change against the M0 head (`72c1072`, built by detached checkout with `cargo xtask build x86_32`, `stat` + `size -A`), re-measured at the final code head `6c01bf9` after the review round's kernel change (the first measurement, at `062bcbb`, is superseded — the review flagged that the table outlived the code head):

| Artifact | M0 head `72c1072` | Code head `6c01bf9` | Delta |
|---|---|---|---|
| kernel `target/rosx-i486/release/rosx-x86_32` | 337,544 B | 337,512 B | −32 B |
| kernel `.text` | 216,155 B | 215,227 B | −928 B |
| kernel `.rodata` | 8,278 B | 8,290 B | +12 B |
| kernel `.data` | 4,852 B | 4,852 B | 0 |
| ROM `target/rosx-i486-user/rom.img` | 807,174 B | 807,546 B | +372 B |

The code shrank (`.text` −928 B: the cell machinery — `take_boxed`, the zero-cell rule, the three name-cell handlers — is gone) and the whole four-argument ABI now costs **−32 B** of x86_32 kernel file; the user side grew 372 B in the ROM because `load_with_args` passes the image directly while the per-app `kernel_box` helper left usrlib. (The intermediate measurement at `062bcbb` was +232 B file / −832 B `.text`; the `isize::MAX` cap and the order test moved codegen slightly.)

Re-verification after the review round (`a36a5fd` caps the span at `isize::MAX`, a kernel change, so the `062bcbb` verdicts above no longer evidence the head):

- `FAIL r244-verify exit=101 head=a36a5fd789c2 seconds=248` — `shell_single_shots_share_one_session` prompt timeout on x86_64, not in the catalog; single-target rerun `PASS ... seconds=5`, a slow first boot per the `xtask-verify` rule.
- `FAIL r244-verify-b exit=101 head=a36a5fd789c2 seconds=166 DIRTY-TREE` — `fat_partition_flow` prompt timeout on x86_64, catalogued; single-target rerun `PASS ... seconds=9`. DIRTY-TREE because a friction line was appended while the suite ran; the verdict is not merge evidence.
- Clean-head re-run after committing the log, tree held still: `PASS r244-verify-c exit=0 head=385fe60b59b5 seconds=663` — gate, builds, `check-isa`, full integration on both arches, boot-test 26 checkpoints, 0 failures, 0 skipped, all green. `PASS r244-test-riscv64 exit=0 head=385fe60b59b5 seconds=31`; 172 tests passed, 0 failed. Kernel units at the review head: 837 passed, 0 failed.

Second review round (order test at `6c01bf9`, sizes at `f47cd7d`) — the order test touches the kernel, so the verdicts re-ran on the final code head, first run, no flake:

- `PASS r244-verify-d exit=0 head=f47cd7d79bcb seconds=650` — gate, builds, `check-isa`, full integration on both arches, boot-test 26 checkpoints, 0 failures, 0 skipped, all green.
- `PASS r244-test-riscv64-b exit=0 head=f47cd7d79bcb seconds=30`; 172 tests passed, 0 failed.
- Kernel units at the final head: `cargo test -p kernel -- --test-threads=1` — 838 passed, 0 failed.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
takeover | resume.sh refused: the worktree held an uncommitted copy of main's tree on the branch head, 5 commits behind origin; recovered by stashing (byte-identical to ca6f913, no unique work) and fast-forwarding | ENV-TRAP | one investigation cycle before the takeover could start
M1 | x86_32 integration first run failed on slices_are_first_class_devices_on_a_partitioned_disk (prompt timeout); catalogued partitioned_hdd_flow flake, single-target rerun passed in 10 s, full-suite rerun passed | ENV-TRAP | one rerun cycle (~5 min)
M2 | x86_32 integration first run failed on fat_partition_mounts_by_autodetection_and_survives_reboot (prompt timeout); catalogued fat_partition_flow flake, single-target rerun passed in 10 s, full-suite rerun passed | ENV-TRAP | one rerun cycle (~6 min)
M3 | check-style counted the read_image doc block as offending because outer_item_extent stops at the first top-level comma, so a Result<A, B> return type reads as ending before the unsafe block; worked around by leaving the optional doc off, scanner untouched | MISSING-FACT | one investigation cycle; the scanner limitation is unfixed
V | first verify attempt failed on slices_are_first_class_devices_on_a_partitioned_disk on x86_64 (prompt timeout); catalogued partitioned_hdd_flow flake, single-target rerun passed in 9 s, full verify re-run passed in 649 s | ENV-TRAP | one verify cycle (~11 min)
review-244 | review found read_image passing a register-carried length to from_raw_parts with no isize::MAX cap — a large elf_len aborts a debug kernel and is UB elsewhere; validate_range now caps the length and a KernelUserMemory test pins it; two stale cell-wire invariants in syscall-edge.md and two wrong impl-log claims fixed in the same round | UNGUARDED | one review round
review-244 | r244-verify first attempt failed on shell_single_shots_share_one_session on x86_64 (30 s prompt timeout); not in the flakiness catalog, single-target rerun passed in 5 s — a slow first boot per the xtask-verify rule, full verify re-run pending | ENV-TRAP | one rerun cycle (~5 min)
review-244 | r244-verify-b failed on fat_partition_flow on x86_64 (catalogued flake, single-target rerun passed in 9 s) and carried DIRTY-TREE because the friction line was appended while the suite ran; verify re-run only after committing the log, tree held still for the whole run | TASK | one extra verify cycle (~4 min)
