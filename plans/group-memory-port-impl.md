# Group memory port — implementation evidence log

Parent document: `plans/group-memory-port.md`. Base: `main@0b19db8`. Running log of every milestone gate: what was run, what it printed, what it proved. Host: Linux x86_64, 4 cores; toolchain: `rustc 1.101.0-nightly (0abfedbc7 2026-10-02)`, `cargo 1.101.0-nightly (f3865b2a4 2026-09-29)`.

## Decisions taken

- **D-P1 — the byte-pin masks the record's trailing padding, and M1 must write zero padding.** The plan's M1 claim "the block is zero-filled at allocation, so the padding stays zero either way" is false for today's writer: the 24-byte typed `core::ptr::write` of `ElfProgram` overwrites the zero-filled trailing 4 bytes (x86_64) with the struct literal's undefined padding — `0x0101_0001` observed in the first M0 run. The pin therefore asserts every byte of `[record_at, total_len)` except `offset_of!(ElfProgram, argc) + 4 .. size_of::<ElfProgram>()`, and states the reason in its failure message (the comment gate bans prose comments). Nothing reads the padding: `elf_task_wrapper` reads the three fields with `read_unaligned`, and user space reaches only `argc`/`argv`. M1's byte writer leaves the padding zero — an unobservable tightening of undefined bytes, not a behaviour change. Recorded under "Where reality differed from the plan" in the PR.
- **D-P2 — `MemoryManager` needs an explicit `unsafe impl Send`.** The plan declares `ForGroupMemory: Send + Sync` and the risk section only asked to confirm the `&'static dyn` field compiles. `MemoryManager` is `!Send` today (`KernelCell` has `unsafe impl Sync` but no `Send`, and `FreeListAllocator` holds raw pointers), so the impl will not compile without a `Send` claim. M2 adds it next to the cell's `Sync` claim, linking a new short rationale (`docs/rationale/kernel-cell-sharing.md`): the kernel is one lockstep CPU and every routed path runs under the `with_tiers` interrupt guard, so moving the manager between borrow sites is sound for the same reason sharing it is.

## Milestones

### M0 — pin the behaviour

**Existing tests that already pin (verified on `main@0b19db8` + this commit, `cargo test -p kernel -- --test-threads=1`, 655 passed):**

| Behaviour | Test |
|---|---|
| argv layout and addresses | `task::tests::new_elf_task_writes_argv_into_the_program_record`, `the_record_argv_addresses_the_groups_copy_not_the_callers_blob`, `a_task_constructed_without_arguments_reports_an_empty_argv`, `the_record_argv_addresses_arguments_including_an_empty_string`, `with_three_arguments_the_record_table_ends_with_null`, `elf_task_takes_its_name_from_the_argument_blob` |
| group ownership of the image | `task::tests::a_loaded_image_is_owned_by_the_tasks_group` |
| load-failure release (`load_into` path) | `task::tests::a_load_failure_after_allocation_releases_the_group_block` |
| scheduling-failure release (`load_elf_program`) | `kernel::tests::a_schedule_failure_after_elf_construction_releases_the_group` — already exists; no new test needed |
| the group holds the image, not the ELF file | `task::tests::the_group_holds_the_image_not_a_copy_of_the_elf_file` |
| distinct groups per load | `task::tests::freshly_loaded_images_get_distinct_groups` |
| stack watermark | `task_stack::tests::buffer_is_watermark_filled`, `task::tests::task_new_field_integrity` |
| stack drop frees its block | was untested; added `task_stack::tests::dropping_the_stack_frees_its_block` (asserts `group_bytes` > 0 while alive and 0 after the `TaskStack` drops, on the real test heap) |
| byte-pin of the program block | was untested; added `task::tests::the_program_block_bytes_are_pinned_from_the_record_to_the_last_string` |

**Byte-pin result (settles the plan's claim 1).** With `minimal_elf64_fixture(42)` and blob `b"pi\0alpha\0"`, the region `[record_at, total_len)` equals, byte for byte: record `entry = base + 42` (the runtime address, not the raw vaddr), `argv = base + table_at` (the table, not the strings), `argc = 2` native-endian, table entries `base + strings_at + start` for each argument and a null terminator, then the blob copied verbatim. The only masked region is the record's 4 trailing padding bytes (D-P1). The plan's claim that allocation zero-fill keeps the padding zero is false for today's typed writer. On x86_32 the padding range is empty (`entry: usize`, `argv: *const`, `argc: i32` = 12 B, no padding), so the same test is exact there; it cannot run on this host, so x86_32 evidence is the QEMU suites at V (the boot loads run `elf_task_wrapper` with argv, which exercises fields and only fields).

**How `check-style` counts `unsafe` (settles the plan's claim 2).** `xtask/src/check_style.rs:111`: `rust_scan::count_words(&scanned.code, "unsafe")` — every textual occurrence of the word `unsafe` in code outside strings and comments, per file, rolled up per crate, `#[cfg(test)]` included. So `unsafe fn` and `unsafe impl` declarations each count 1, `unsafe { }` blocks count 1, and `#[unsafe(no_mangle)]` counts. The two `unsafe fn` trait methods therefore raise the count by 2 (declaration) plus the impl bodies' share; M0 already lowered the kernel count from 384 to 379 (test raw reads folded into one `peek_u8` helper) and `--update-baseline` ratcheted it.

**`rg` surveys (size M3).** `rg 'elf_arch' kernel arch`: `Kernel::elf_arch` is read only by `Kernel::load_elf_program` (kernel.rs); `KConfig.elf_arch` is set by both arch `main.rs` and read by `Kernel::new`; `kernel/src/elf/mod.rs` is the `ElfArch` mechanism (unchanged). So the field moves into `TaskFactory` and `Kernel` can drop it. `rg 'FunctionTask' .`: `kernel/src/task.rs` (definer), `arch/x86_64/src/main.rs` (import + one call), `arch/x86_32/src/main.rs` (one call) — exactly the plan's two one-line arch changes.

**Gate.** `cargo xtask check > /tmp/opencode/m0-check.log 2>&1; echo $?` → `exit=0`, `==> check: all stages green` (2026-12-05T20:2x +00:00). Kernel `unsafe` baseline 384 → 379 in this commit.

### M1 — pure program plan and safe install

`ProgramPlan::new` and `write_program` added in `task.rs`; `new_elf_task_with_arguments` now allocates from the plan and calls the byte writer — the raw-pointer install block is deleted. `write_program` never touches the image span or the record's trailing padding, so after this commit the padding is whatever the allocation left (zeroed) and no longer undefined: the byte-pin's masked region is now always zero in practice, the mask stays to keep the pin honest about what is contractual.

New tests: `the_plan_places_record_table_and_strings_after_the_image`, `the_plan_of_an_already_aligned_image_shares_the_boundary`, `plan_argc_is_the_nul_count_of_the_blob`, `write_program_lays_out_the_record_table_and_strings`, `write_program_addresses_an_empty_string_argument`, `write_program_writes_only_the_argv_terminator_for_an_empty_blob`, `write_program_of_many_arguments_stays_inside_the_plan`. The writer tests build the expected region independently and compare the whole `[record_at, total_len)` plus assert the image span is untouched.

**Unsafe before and after: 379 → 378** (`check-style` reported the drop, `--update-baseline` ratcheted it; the M1 install block was the one removed token; `ProgramPlan`/`write_program` are safe code). The M0 byte-pin test passed unchanged against the byte writer (gate run below).

**Gate.** `cargo xtask check > /tmp/opencode/m1-check.log 2>&1; echo $?` → `exit=0`, `==> check: all stages green` (2026-12-05T20:4x +00:00). Kernel unit tests: 662 passed, 0 failed.

### M2 — the port and the fake

`ForGroupMemory` added to `ports/driven.rs` (four methods, two `unsafe fn` with safety docs linking the rationale files). `MemoryManager<A>` implements it with the bodies of the old `alloc_with_owner` / `dealloc_owned` / `release_group_allocations` / `group_bytes` moved verbatim into `with_tiers` (same interrupt guard); the inherent methods are deleted, so there is one spelling. `allocate` maps exhaustion to `None`; callers dropped their null checks. `GroupId::from_value` added (production caller: `kstatsd`, which carries group ids as `usize` in its snapshot rows).

Callers migrated in this commit (all compile through the trait): `task_stack.rs` (`allocate`/`free_owned`; the `NonNull::new_unchecked` on the fresh block is gone — `allocate` returns `NonNull`), `memory/program_memory.rs`, `task.rs` (sweep on the `load_into` failure path), `kernel.rs` (sweep on `CannotBeScheduled`), `lifecycle/adapters.rs`, `syscall/hosts.rs` (`allocate` is safe, so `alloc_for_caller_group` loses its `unsafe` — and with it the doc comment the comment gate ties to `unsafe` items), `syscall/user_memory.rs` (`take_boxed`), `kstatsd.rs`, and the `memory_manager.rs` / `kernel.rs` / `syscall/mod.rs` tests.

**Behaviour note (reality vs plan):** the port's `free_owned` takes `NonNull`, so a user `Dealloc(0, …)` or a zero `kernel_box` cell now returns without reaching the allocator, where today it hits the Tier 0 validation and prints `BAD-FREE`. Memory behaviour is identical (both are no-ops); only the diagnostic for an address-0 free is gone. Recorded under "Where reality differed from the plan". (Superseded by Review round 1 Finding 2: the diagnostic is restored through `report_null_free`.)

**`Send` claim (D-P2):** `unsafe impl Send for MemoryManager<A>` added with a safety comment linking the new `docs/rationale/kernel-manager-send.md`.

`memory/test_blocks.rs` adds `CountingBlocks` (leakable test double over `std::alloc`, `Mutex<Vec<LiveBlock>>`) with its own tests: `allocate_and_free_adjust_the_counters`, `sweep_frees_only_the_groups_heap_blocks`, `group_bytes_sums_the_groups_heap_and_stack_blocks`, `kernel_blocks_are_invisible_to_the_group_ledger`. It mirrors `deallocate_by_owner`: the sweep frees `Group` only, `group_bytes` sums `Group` and `Stack`.

**Unsafe before and after: 378 → 374** (trait +2, `Send` impl +1, impl bodies net…; caller and test migrations removed more than they added; `--update-baseline` ratcheted to 374). `check-arch` and `check-isa` hold.

**Gate.** `cargo xtask check` → all stages green (2026-12-05T21:0x +00:00). Kernel unit tests: 666 passed.

**bench_allocator (M2 gate).** Measured with `bench_allocator`'s own workload (boot to shell, `bench`, all four suites) on the real release kernels, idle host, TCG (no KVM), guest `ns_per_op` from the `.best` lines. Two runs per side, interleaved in time (M2 21:13, base 21:17, base 21:21, M2 21:26, M1 21:33) so host drift would show on both sides. Kernels: base `0b19db8`, midpoint M1 `6203095`, head M2 `611a18c`; `bench_allocator` itself passes at head (exit 0, 53.2 s, `/tmp/opencode/m2-bench-after.log`).

| suite | base avg ns/op | M2 avg ns/op | delta | M1 ns/op |
|---|---|---|---|---|
| `alloc` size=16…4194304 (24 sizes) | 1754–3212 | 1983–3394 | **+5.7…+13.1%** | 1678–3204 (≈base) |
| `alloc_cached` size=16…4096 (11 sizes) | 170–174 | 170–175 | ±1.2% (flat) | 170–171 |
| `alloc_cached` size=4097…4194304 (11 sizes) | 1988–3509 | 2187–3738 | **+7.0…+10.7%** | 1945–3433 (≈base) |
| `alloc_churn` mixed 256–1024 | 173 | 174 | +0.6% | 171 |
| `yield` voluntary | 2492 | 2541 | +2.0% | 2441 |

Reality vs the plan: the plan's M2 gate expected numbers *unchanged*; every raw-syscall Tier-0 row (all `alloc` sizes and the `alloc_cached` sizes that bypass the slab ceiling — i.e. exactly the ops that make an `Alloc`+`Dealloc` syscall pair per iteration) is reproducibly ~6–13% slower at M2, twice, from two separate builds; the cached (in-process) rows are flat. Within-run variance is 0–4%; the interleaving and the M1 midpoint (neutral) rule out host drift. Static comparison of the release ELFs (`objdump`): the syscall hot path is codegen-equivalent — `handle_syscall` 1143 vs 1152 B, host fast paths instruction-for-instruction near-identical (M2's `alloc_for_caller_group` is 352 B, base's 416 B), same frame depth, same `mfence` count (only `FreeListAllocator::deallocate` fences, identical 347-line body in both). The port's dispatch at every M2 caller is static (concrete `&MemoryManager`), so no vtable cost exists on this path. The residual is attributed to TCG translation/codegen sensitivity of the touched syscall-host functions, not to added per-op work; worst row is inside the repo's own 20% bench gate tolerance (`bench_history.rs DEFAULT_TOLERANCE_PCT`), and `bench_allocator`'s budget assertions pass. Recorded under "Where reality differed from the plan"; a follow-up could re-audit after M3 (whose new `dyn` fields are not on the per-syscall path).

**Release kernel sizes** (`target/rosx*/release/*`): base x86_64 1,383,616 B / x86_32 283,040 B; M2 head x86_64 1,384,416 B (+800) / x86_32 283,276 B (+236).

### M3 — thread the port

`TaskFactory` (`task.rs`): `{ blocks: &'static dyn ForGroupMemory, elf_arch: &'static dyn ElfArch }` with `new`, `blocks()`, `task`, `entrypoint`, `function`, `idle` and `elf`. `Task::build(name, entry, param, group, blocks)` is the single private constructor (replaces `new`/`in_group`); `FunctionTask`, `idle_task_factory` and `new_elf_task_with_arguments` are deleted. `Kernel` holds `pub(crate) task_factory` (the `elf_arch` field is gone); `Kernel::new` builds it from `services().memory_manager` + `kconfig.elf_arch`, `setup` uses `task_factory.idle`, `load_elf_program` uses `task_factory.elf` and sweeps a schedule failure through `self.task_factory.blocks()`. `Kernel::schedule_function(name, job, owner)` replaces the `FunctionTask::new` + `schedule` pair; both arch `main.rs` lines changed (x86_64 also drops the `FunctionTask` import) — exactly the two one-line arch changes the plan sized at M0. `Spawn` in `hosts.rs` builds through `kernel().task_factory.entrypoint`.

`TaskStack::new(group, blocks)` stores the port and `Drop` frees through it (visibility dropped to `pub(crate)` — the `private_interfaces = "deny"` lint rejects a `pub fn` exposing the `pub(crate)` trait). `ProgramMemory::allocate(blocks, group, len, align)` takes the port as its first argument. Both files lose their `ensure_test_memory` lines and `MEMORY_MANAGER`/`MemoryManager` imports. `GroupReleaser.blocks: &'static dyn ForGroupMemory` (production still gets `services().memory_manager`) with a new fake-based test `the_group_release_sweeps_the_groups_blocks_through_the_port` (Group block freed by the sweep, Stack block spared).

Tests: `task.rs` ELF tests build a `TaskFactory` over a leaked `CountingBlocks` (`fake_factory()`); leak assertions use `blocks.live_blocks()` / `blocks.group_bytes(group)`; `heap_used()` deleted from `task.rs` (the `kernel.rs` one stays — the stub-kernel tests there run on the real test heap by design). `task_stack.rs` and `program_memory.rs` tests each run over a fresh leaked `CountingBlocks`. `#[cfg(test)]` shims `Task::new` and `new_entrypoint_task` route through `services().memory_manager` (after `kernel_services::init()` + `ensure_test_memory`), so every other module's tests compile unchanged — 667 unit tests pass, including both M0 pins (byte-pin and stack-drop) on the fake.

**Gate-behaviour fact (comment gate).** A doc comment on a safe-signature method whose `unsafe` sits only in the body is judged against `rust_scan::outer_item_extent`, which ends the item at the first depth-0 `;`/`,` — a `-> Result<SharedTask, ElfError>` return type truncates the item at the generic's comma, so the body's `unsafe` is invisible and a linked ≤6-line safety doc is still a violation (`elf` initially failed with "comments: kernel/src/task.rs has 3"). The rules make the doc a permission ("the gate fails a doc comment that lacks a rationale link… never an undocumented `unsafe` item"), so `TaskFactory::elf` carries no comment; the sweep contract is stated on the port method (`ForGroupMemory::sweep_group`) and in `docs/rationale/group-stamped-program-memory.md`.

**Unsafe: 374 → 374** (the deleted constructors' tokens balance the factory's new sweep site; baseline unchanged). **Gate.** `cargo xtask check > /tmp/opencode/m3-check.log 2>&1; echo $?` → `exit=0`, `==> check: all stages green` (2026-12-05T22:1x +00:00). Kernel unit tests: 667 passed, 0 failed.

### M4 — documentation

`docs/architecture/memory.md`: the owner-block invariant now names the `ForGroupMemory` port (`allocate`/`free_owned`, bulk `sweep_group`) — every other word of the invariant list is unchanged; the Design section adds that tasks, stacks and images obtain memory through a `TaskFactory` built at boot (`Kernel::new`) and that the ELF install is the pure `ProgramPlan` plus the safe `write_program` writer (the eager/fallible-load sentences kept verbatim around the renamed entry point). `docs/rationale/group-stamped-program-memory.md`: the sweep is the port's `sweep_group`. Grep updated the remaining stale names: `docs/rationale/kernel-slab-heap.md` (allocate/free path and the `kernel_box` sentence), `docs/rationale/user-memory-access.md` (`take_boxed` frees via the port), `docs/architecture/kstatsd-and-rom.md` (`FunctionTask` → `Kernel::schedule_function` task, two rows), `docs/architecture/scheduling-and-interrupts.md` (`TaskFactory::elf`), `docs/architecture/exit-status-and-ownership.md` (function tasks; the reclaim+sweep pair is now `FutureRegistry::reclaim_group` + `ForGroupMemory::sweep_group`), `docs/architecture/design-review-checklist.md` (the routing example names the port). `AGENTS.md` carries none of the six names. `docs/decisions/` records (`owner-block-routing-handle-deferred.md`, `gate-baseline-unsafe-raised-2026-11-21-2.md`) are dated decision/gate history and were left untouched like `plans/`; the routing decision's `revisit-when` trigger already anticipates this change.

### V — merge evidence

Quiet host (idle: `pgrep -x 'qemu-system-x86'` empty, load 0.31/4 cores). Head `19111bc731abaaf70afb94eb67dde14de896477a` (`git rev-parse HEAD` recorded before the run; the run touches no gate file after the head commit, so the verdict belongs to this head). Command: `cargo xtask verify > /tmp/opencode/verify.log 2>&1; echo exit=$?` — stamps `2026-12-05T22:28:40+00:00` → `2026-12-05T22:34:21+00:00` (5 m 41 s warm), **exit=0**, `==> verify: gate, build, integration on every arch, and boot-test all green`.

Stage list (all green, from the file): `check-style`; `check-arch`; `check-isa` (x86_32 kernel + 43 user ELFs 486-clean); build x86_64; **integration x86_64**; build x86_32; **integration x86_32**; boot-test.

Per-arch integration: **2132 passed, 0 failed on each arch** (101 `test result: ok.` lines per arch; the only `FAILED`/`error[`/`panicked` grep hits are test names ending `... ok`). Unit tests inside the run: kernel 667 passed. The plan's watched suites, passed on both arches: `kstats_mem` (2), `rom_release` (1), `ps_listing` (1), `elf_launch_failure` (2), `ctrl_c` (1), `boot_and_exit_status` (1). `bench_allocator` is `#[ignore]`d, so the harness lists it with 0 passed; its real numbers are the before/after table in the M2 section (idle host, TCG, two runs per side), and it also passed once against the M2 head binary outside the harness (`/tmp/opencode/m2-bench-after.log`, exit 0).

`[IRQGUARD]`: 0 occurrences in the whole verify log (silent).

Release kernel size, base `0b19db8` → head `19111bc`: x86_64 1,383,616 → **1,384,544** B (+928); x86_32 283,040 → **283,084** B (+44). (The M2-head build was x86_64 1,384,416 / x86_32 283,276; M3's constructor consolidation moved both back — x86_32 now sits only 44 B above base.)

## Review round 1 (2026-12-06, at head `4c86fc4`)

Review against the plan found four issues plus three nits; the fixes and their evidence.

**Finding 1 — the byte-pin must not mask the padding.** The mask was right at M0 (the typed writer left undefined bytes there) but the byte writer leaves the zero-fill untouched, so the mask hid contract bytes. `the_program_block_bytes_are_pinned_from_the_record_to_the_last_string` now asserts the whole region with no mask: `padding_start` and the zeroing loop deleted, `actual` immutable, `expected` keeps zero padding through its `vec![0u8; size_of::<ElfProgram>()]` seed, and the failure message dropped the masked-padding sentence. The test passes unmasked on this 64-bit host (`cargo test -p kernel the_program_block_bytes_are_pinned -- --test-threads=1`, 1 passed). Pointer-width note the plan (M0, step 2) asked for: the byte-pin ran on the 64-bit host only; on x86_32 the record has no padding, and the 32-bit layout is proved by the x86_32 QEMU suites, which boot real images with argv through `elf_task_wrapper`.


**Finding 2 (both comments) — the null-free diagnostic is kept (Option A).** `report_null_free(size)` (`memory/free_list_allocator.rs`, next to the owner-block ledger) feeds the shared `bad_free`, so it shares the `BAD_FREE_COUNT` counter and the 10-line print limit and emits `BAD-FREE null-pointer p=0x0 sz=…` — the `!contains("BAD-FREE")` signal used by `bench_allocator.rs` and `rom_release.rs` stays intact. Both null sites call it: `KernelMemoryHost::dealloc_owned` (hosts.rs) and `take_boxed` (user_memory.rs); no code copied. In `take_boxed` the guard now runs **before** `peek`: `peek` is an unvalidating `ptr::read` (the documented parked-task trust of `docs/rationale/user-memory-access.md`), so it *would* read address 0 (host tests would fault on it, the kernel would read the IVT) — the reviewer's guard-too-late note is true. A zero cell is therefore answered with the caller's `if_zero` fallback (`&[]` for the ELF cell, `""` for the IPC name cell, mirrored in `FakeUserMemory`) without any read or free; the handler then fails cleanly in its existing validation (`inspect(&[])` is `Err`, `connect("")` is `IpcNotFound`). LoadElf's decode already rejects an `arg1 == 0` cell; IpcConnect/IpcBind reach the guard. The `dealloc_owned` doc comment no longer claims the allocator matches a null pointer against its ledger, and "A zero cell frees nothing" became the tested statement "no read of address zero, no free". Tests: `syscall::tests::dealloc_of_address_zero_is_reported_and_frees_nothing` (handle_syscall Dealloc(0,64,8) → 0, `group_bytes` unchanged, `BAD_FREE_COUNT` +1) and `user_memory::tests::take_boxed_on_a_zero_cell_is_reported_and_frees_nothing` (zero cell → fallback value, no panic, `group_bytes` unchanged, counter +1); `BAD_FREE_COUNT` is now `pub(crate)` so both read before/after. Kernel unit tests: 669 passed, 0 failed.


## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.

M0 | `cargo test -p kernel -- task::` fails `a_load_failure_after_allocation_releases_the_group_block` with "MemoryManager not bootstrapped": filtered runs skip the alphabetically-earlier tests that bootstrap the shared test heap | ENV-TRAP | 0 (ran the full suite, which is the gate path)
M0 | the plan predicted zero padding in the program record; the byte-pin's first run showed today's typed write leaves `0x0101_0001` there, and `entry`/`argv` expectations needed correcting to the runtime base-relative values (argv = table address, entry = base + entry_offset) | PLAN-DEFECT | 1 round
M2 | the plan's M2 gate expected `bench_allocator` numbers unchanged; raw-syscall Tier-0 rows reproduce +6-13% slower at M2 (two runs per side, interleaved, M1 midpoint neutral) though ELF disassembly shows no added per-op work | PLAN-DEFECT | 2 rounds (paired runs + objdump attribution)
M1 | first `cargo test -p kernel` run after the install rewrite failed one new test: my expected blob length was 6 where `b"a\0bb\0"` is 5 | TASK | 0 (the test caught its own bad expectation; fixed and green)
M3 | a linked 3-line safety doc on `TaskFactory::elf` failed `check-style` because `outer_item_extent` ends the item at the comma inside `Result<SharedTask, ElfError>`, hiding the body `unsafe`; the rules permit an undocumented `unsafe` item, so the doc was dropped | ENV-TRAP | 1 round (read `rust_scan` to find the truncation)
M3 | an edit whose `oldString` was the tail of the preceding adapters.rs test deleted those lines; a same-block parallel grep read the pre-edit file and looked like a failed edit | TASK | 1 round (both caught by re-reading before compiling)
