# UserMemory fallible copy-in/copy-out — implementation evidence log

Parent document: `plans/user-memory-copy.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 characterisation scope: the plan names eight areas; existing tests already pin `send_message`, `load_elf`, the futures out-pointers and the rom out-pointer, so M0 added four tests only for the uncovered gaps. Reason: pinning what is not yet pinned; duplicating green tests adds no evidence.
- The plan's first **Unverified:** (stack headroom for the 128 B `process::print` copy buffer) is settled at M2: `cargo xtask test` on both arches passed with the buffer in place (2530 tests each, boot-test green).
- M2 doc split: the plan puts `docs/rationale/user-memory-access.md` in M3, but M2's code falsifies the rationale's trust claims ("the kernel trusts it", "Nothing checks this", the borrow-discipline bullets), and the same-commit rule says a document whose claim turns false changes with the code. M2 rewrites the rationale; M3 keeps the `syscall-edge.md` sync and the negative-path tests. Reason: execute-plan step 2.
- M2 `WriteData` bound: the edge refuses `len > MAX_DATA_BYTES` (`pub(crate)` in `data_manager.rs`, no duplicated constant) with `IpcDataTooLarge` before any allocation. Reason: a copy-based edge must not allocate a user-chosen size before the manager's cap; the error code is exactly what the manager answers today.
- M2 `ReadData` bound: the destination buffer is `min(len, MAX_DATA_BYTES)`. The manager can never copy out more than `MAX_DATA_BYTES` (payloads are capped at write), so the clamp preserves today's short-read semantics byte for byte. Reason: bounded allocation without a behaviour change.
- M2 `LoadElf` blob hand-off: `blob.clone()` at the host call. `first_argument` returns a `&str` borrowed from the blob and the host trait takes the `Vec` by value, so one of them must be copied. The clone is **not** cost-identical to the old `Vec::from(blob)`: the old arm made one allocation, the new arm makes two (`vec![0u8; blob_len]` plus the clone) and zeroes once more. The blob is capped at `MAX_ARGUMENT_BYTES` (512 B), so the effect is small. Reason for keeping the clone: borrow checker, and a second small allocation beats threading an owned name through the host trait for a bounded size. (Review of `af6e9f0` corrected the original "cost parity" claim.)
- M2 `InBlock` side effect: the port is read into a kernel buffer before the copy to user memory; if the copy fails, the port read already happened. The borrow-based code could not fail after authorization. Reason: inherent to copy semantics — the host trait takes `&mut [u16]`; the read is authorized and bounded.
- M2 fake contract: `FakeUserMemory` answers `Err(InvalidAddress)` for out-of-arena addresses instead of panicking; `the_fake_refuses_addresses_outside_its_arena` became `the_fake_answers_an_error_for_addresses_outside_its_arena`. Reason: the trait contract is `Result`, and the negative-path tests M3 adds need `Err`, not a panic.
- M2 test rename: `send_message_borrows_the_envelope_for_the_manager_call` became `send_message_forwards_a_copy_of_the_envelope_to_the_manager`. Reason: a test name is a claim; M2 retires the borrow contract.
- M2 print end-of-input: a sequence truncated at the end of the input answers `UserTextNotUtf8`. The plan requires carrying an incomplete sequence across chunk boundaries but does not state the end-of-input case; strict UTF-8 says a truncated sequence is invalid. Reason: the plan's intent — kernel-validated UTF-8. **Superseded by the review fix below:** erroring lost the bytes of a `stdio::write` call whose read boundary split a code point; print now replaces each invalid sequence with one `U+FFFD` and never fails on text.
- M2 unsafe baseline: the kernel crate dropped 380 → 376 (six raw-view helpers retired, two copy helpers added); `cargo xtask check-style --update-baseline` and the code ride in the same commit. A drop needs no decision record.
- Merge of `origin/main` (2026-12-22, main had gained #237/#238/#240/#242): two textual conflicts — `system/src/error.rs` (main's list shrank 43 → 39: ten `Port*`/`Mmio*` codes became five `Io*` codes plus `IpcInvalidName`; resolved as main's 39 + our two 0x0A codes = 41) and `kernel/src/syscall/user_memory.rs` (main added `write_io_grant` from #240; resolved by adding it as the fallible eleventh method — `validate_range` on `IoGrant`'s size/align, then `poke` — in trait, `KernelUserMemory` and `FakeUserMemory`).
- Merge migration of main's new call sites onto the fallible contract: `io.rs` `Acquire` answers `write_io_grant`'s `Result` like the futures out-pointers; `ipc.rs` `ListClasses`/`ListServices` (from #238) copy through a kernel-owned buffer and copy the rows back. Main's tests passed unmodified, but the observable behaviour is **not** byte-identical: the encoder writes only the header and the rows, while the copy-back writes the whole zeroed buffer, so bytes after the last row (and a buffer shorter than the header) are now zeroed where the old code left them untouched. Conforming readers are unaffected — `usrlib` passes zeroed buffers and reads only up to the reported `needed` — and copying only the written bytes would need a new "bytes written" out of `system::ipc_registry`'s encoders (a `system` API change, stop-and-ask), so the zero-fill stands and this entry records it. (Review of `af6e9f0` asked for exactly this correction.) A granted-but-unreportable `IoGrant` after a failed write is accepted, the same trade as M2's `InBlock` port-read side effect — the null out-pointer is still refused before the table is consulted.
- Merge decision — registry listing bound: `ListClasses`/`ListServices` refuse `buf_len > MAX_DATA_BYTES` with `IpcDataTooLarge` before allocating. The fallible contract forces a kernel-owned buffer where the borrow-based arm allocated nothing, so the edge must not allocate a user-chosen size; `MAX_DATA_BYTES` is the IPC domain's existing per-call transfer budget (far above any legitimate registry listing), and no new error code was introduced — an ABI addition would need the maintainer. `ListServices` keeps `take_boxed` first (rejected calls still free the cell); `ListClasses` checks the bound first (no cell).
- Merge doc touch: `syscall-edge.md`'s registry sentence now names the bound and the kernel-owned copy, and its zero-cell refusal is attributed to the adapter's rule in `handle` rather than to `decode` (main's sentence said `decode`; the check is the `take_boxed` rule in the handler — the sentence rode along because the merge edits the same line).

### Invariants held (design-review checklist, M2)

- §1 dependencies point down only: the one new cross-module `use` is `crate::ipc::data_manager::MAX_DATA_BYTES` in `kernel/src/syscall/ipc.rs`, edge to the module below it. Kept true by the import list of `ipc.rs`.
- §1 name a lower layer by a trait: the call sites still speak only to `UserMemory` and the host traits; `MAX_DATA_BYTES` is a number, not a concrete type. Kept true by the `handle` functions in the five domain files.
- §1 keep a trait small / no test-only production surface: `validate_range` is private to `user_memory.rs` and called by every `KernelUserMemory` method; `UserMemError::to_reg` is called by every migrated site. Kept true by `kernel/src/syscall/user_memory.rs`.
- §5 validate once, in the kernel: `validate_range` is the single validation authority inside the adapter; no call site re-checks a range. Kept true by `user_memory.rs` and the twelve migrated sites.
- §5 wire split: the wire change (M1, `system/src/error.rs`) is its own commit; M2 changes no number on the wire. Kept true by the commit history.
- §5 size budget: no wire layout changes; the new kernel-side budgets are 128 B stack (`print_text`), ≤ 64 KiB heap (`WriteData` payload, `ReadData` buffer, both `MAX_DATA_BYTES`) and ≤ 32768 words heap (port blocks, the authority's `BLOCK_WORDS_MAX`). Kept true by `PRINT_CHUNK_BYTES` in `process.rs` and `MAX_DATA_BYTES` in `ipc.rs`.
- IF=0 bounds: `print_text` is O(len) — the same order as the borrow-and-print it replaced. The bounded arms copy a register-decided length the validation caps (64 KiB, 512 B, 32768 words). `print_text` alone has **no cap on `len`**: before the review fix it validated per chunk, so a range overflowing `usize` could print earlier chunks before the error; it now runs `validate_range` over the whole span before the first copy, so the overflow answer precedes any output, and the per-chunk copies stay bounded by the caller's own `len`. Kept true by `print_text` in `process.rs` and the bulk arms of `ipc.rs`/`port.rs`. (Review of `af6e9f0` flagged the original line; the fix is the code, not just the wording.)

## Milestones

### M0 — pin the behaviour

Edits (no production code changed):

- `kernel/src/syscall/process.rs`: `print_passes_zero_length_and_multibyte_text_through_unchanged` — pins that `Print` forwards exactly what `read_str` returns (empty string for `len: 0`, multi-byte UTF-8 unchanged) and answers 0.
- `kernel/src/syscall/ipc.rs`: `write_data_forwards_a_zero_length_payload` — pins that `len: 0` reaches `IpcHost::write_data` as an empty payload and the token is packed.
- `kernel/src/syscall/ipc.rs`: `read_data_answers_a_host_error_and_leaves_the_destination_untouched` — pins that a host error answers its `ErrorCode` and the user destination keeps its bytes.
- `kernel/src/syscall/port.rs`: `port_blocks_with_a_zero_count_pin_only_the_edge_after_a_fake_grant` — pins that, once a grant exists, `raw_count: 0` performs the word call with an empty slice, answers 0 and writes nothing. The test covers only the edge after a fake grant: the real authority refuses a zero count (`validate_block` in `kernel/src/io_authority.rs` answers `IoRequestInvalid`), a fact the review on `af6e9f0` surfaced and the name now says.

Host-signature finding — settles the plan's second **Unverified:** by inspecting `kernel/src/syscall/hosts.rs` and `kernel/src/ipc/data_manager.rs`:

- `IpcHost::write_data(&self, connection, payload: &[u8])` (`kernel/src/syscall/ipc.rs`) forwards to `services().ipc_manager.write_data(task, connection, payload)` (`hosts.rs`, `KernelIpcHost`); `IpcDataManager::write` copies the payload into a kernel-owned `Vec<u8>` immediately (`data_manager.rs`). The user slice never outlives the call.
- `IpcHost::read_data(&self, token, destination: &mut [u8])` forwards to `IpcDataManager::copy_out`, which copies from the kernel-owned payload into the destination and answers the count.
- Consequence for M2: neither host trait needs a callback or a signature change. The syscall edge copies user bytes into a kernel-owned buffer, passes a slice of it to the host, and copies results back. `ProcessHost::print` (`&str`), `ProcessHost::load_elf` (`&[u8]` + `Vec<u8>`) and `PortHost::read_words`/`write_words` (`&mut [u16]` / `&[u16]`) take slices and owned vectors the same way.

Gate:

- `cargo test -p kernel -- --test-threads=1` — 759 passed; 0 failed (755 before, +4 new; all four new tests ran green on unchanged code). What it proves: the behaviour the four tests pin is the behaviour M2 must keep or change on purpose.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` — `PASS check exit=0 head=287701debd8b seconds=127 DIRTY-TREE`. DIRTY-TREE because the tests were uncommitted at run time; the gate result stands for the tree it ran on, and the same tree is what the commit below carries.
- Clean-head re-run on the committed tree: `PASS m0-check exit=0 head=09a663b8f884 seconds=27`. M0 commit: `09a663b`.

### M1 — add error codes to `system/src/error.rs`

Edits:

- `system/src/error.rs`: added `UserPointerInvalid = 0x0A01` and `UserTextNotUtf8 = 0x0A02` to `ErrorCode` — a new `0x0A` domain after the `0x09` ROM codes — with the matching `from_code` arms; `ALL_ERROR_CODES` grew 43 → 45. `to_reg` is generic over the discriminant and needs no change.
- Checked every other enumerator before editing: `kernel/src/handle.rs` (21 codes) and `usrlib/src/error.rs` (34 codes) hold curated subsets in test arrays, and every `From<ErrorCode>` and match on `ErrorCode` has a wildcard arm; usrlib decodes only through `from_code`. Nothing outside `system/src/error.rs` changes, matching the plan's "unchanged: `protocol/*`, `usrlib/`".
- Stop-and-ask trigger checked: this is the ABI addition the plan marks "maintainer-approved", and PR #243's body — written by the maintainer — records the same approval for these exact two codes, isolated in its own commit per checklist §5. No other `system`/`protocol/*` change rides this commit.

Gate:

- `cargo test -p system` — 96 passed; 0 failed. `every_error_code_variant_roundtrips_through_the_register_codec` now round-trips 45 codes, proving `to_reg` and `from_code` agree on both new codes.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` — `PASS m1-check exit=0 head=09a663b8f884 seconds=47 DIRTY-TREE` (dirty: the edits were uncommitted at run time; the pre-commit hook re-runs the gate on the committed tree).
- Clean-head re-run on the committed tree: `PASS m1-check-clean exit=0 head=3b6c03361bde seconds=24`. M1 commit: `3b6c033`.

### M2 — refactor `UserMemory` and migrate call sites

Edits:

- `kernel/src/syscall/user_memory.rs`: the trait now answers `Result<_, UserMemError>` on every method — `copy_in`, `copy_out`, `read_message`, `write_message`, `write_u32`, `write_i32`, `write_wait_event`, `write_rom_ref`, `read_words`, `write_words`; `take_boxed` is unchanged. The borrow-returning methods (`read_str`, `read_bytes`, `write_bytes_mut`, `words`, `words_mut`) are gone. `validate_range` is the single validation authority (zero, `addr + len` overflow, alignment); `KernelUserMemory` keeps only `peek`/`poke`/`peek_slice`/`poke_slice` as raw ops, each behind a validating typed method. `UserMemError::to_reg` maps `InvalidAddress` → `UserPointerInvalid`, `InvalidUtf8` → `UserTextNotUtf8`.
- `kernel/src/syscall/process.rs`: `Print` copies through `print_text` — 128-byte stack chunks, UTF-8 validated on the kernel-owned buffer, incomplete trailing sequence (≤ 3 bytes) carried across a chunk boundary, invalid or end-truncated UTF-8 answers `UserTextNotUtf8`, `len == 0` still prints `""` (M0-pinned). `LoadElf` copies the blob into a kernel `Vec` before validating; the host call keeps today's cost (`blob.clone()`).
- `kernel/src/syscall/ipc.rs`: `SendMessage` reads an owned `Message`; `WriteData` pre-checks `len > MAX_DATA_BYTES` (`pub(crate)` from `data_manager.rs`) before allocating; `ReadData` clamps the destination buffer to `MAX_DATA_BYTES` and copies out the reported count.
- `kernel/src/syscall/port.rs`: `In`/`InBlock`/`OutBlock` move through kernel-owned word buffers; authorization still answers before a null out-pointer (`Ok(_) if out_ptr.0 == 0` arm kept).
- `kernel/src/syscall/futures.rs`, `kernel/src/syscall/rom.rs`: out-pointer writes answer the error register on failure.
- `FakeUserMemory`: out-of-arena addresses answer `Err(InvalidAddress)`; `writes()` recording kept; the panic-expectation test became an Err-expectation test.
- `docs/rationale/user-memory-access.md`: rewritten — the trust claims it made ("the kernel trusts this", "Nothing checks this", the borrow bullets) are false after this commit; the same-commit rule moves the doc with the code (rest of plan: M3 syncs `syscall-edge.md`).
- `xtask/style-baseline.txt`: `unsafe kernel 380 → 376`.

New `unsafe` tokens (record per `record-unsafe-or-baseline-raise`; net count drops 13 → 9 in `user_memory.rs`):

- `kernel/src/syscall/user_memory.rs:88` — `peek_slice`: one `copy_nonoverlapping` into a kernel slice; callers validate range and `align_of::<T>()` first (reason: the slice-copy primitive behind every typed read).
- `kernel/src/syscall/user_memory.rs:98` — `poke_slice`: one `copy_nonoverlapping` from a kernel slice; callers validate range and `align_of::<T>()` first (reason: the slice-copy primitive behind every typed write).

Gate:

- `cargo test -p kernel -- --test-threads=1` — 759 passed; 0 failed. What it proves: every M0 characterization claim survives the refactor, including `"print "`, `"print héllo"`, `authorize_block`/`read_words`/`write_words` call strings.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` — first run failed on four fixable violations (2 doc-comment lines without a rationale link, two missing final newlines, unsafe ratchet); all fixed at the cause, then `PASS m2-check exit=0 head=3b6c03361bde seconds=29 DIRTY-TREE` (dirty: edits uncommitted at run time; the pre-commit hook re-runs on the committed tree).
- `bash .claude/skills/xtask-verify/scripts/suite.sh m2-test-x86_64 cargo xtask test` — `PASS m2-test-x86_64 exit=0 head=3b6c03361bde seconds=315 DIRTY-TREE`; log shows 2530 tests passed, 0 failed, boot-test 26 checkpoints / 0 failures (2 skips: real-kernel-boot cases need a pre-built boot disk, out of the `test` flow). What it proves: the 128 B print buffer and every migrated arm boot to the shell and pass the full integration suite on x86_64 — the plan's first **Unverified:** (stack headroom) is settled for x86_64.
- `ROSX_ARCH=x86_32 bash .claude/skills/xtask-verify/scripts/suite.sh m2-test-x86_32 cargo xtask test` — `PASS m2-test-x86_32 exit=0 head=3b6c03361bde seconds=273 DIRTY-TREE`; log shows 2530 tests passed, 0 failed, boot-test 26 checkpoints / 0 failures (same 2 skips as x86_64). What it proves: the plan's first **Unverified:** is settled on both arches — the 128 B print buffer and every migrated arm boot to the shell on the 486 baseline.

### M3 — negative-path tests and documentation sync

Edits:

- `kernel/src/syscall/user_memory.rs`: four negative-path tests on the production adapter — null address, `addr + len` overflow, zero-length access never consulting the address, and misaligned `u32`/`i32`/`WaitEvent`/`Message`/word-slice addresses — all asserting `Err(InvalidAddress)`; every one is refused by `validate_range` before any raw op, so the tests never dereference.
- `kernel/src/syscall/process.rs`: `print_answers_the_utf8_code_for_an_invalid_byte_and_a_truncated_tail` (invalid byte answers `UserTextNotUtf8` printing nothing; a sequence truncated at end-of-input prints the valid prefix first, then answers the code) and `print_carries_a_multibyte_sequence_across_the_chunk_boundary` (a `€` split across the 128 B boundary prints cleanly in two calls).
- **Bug found and fixed in M2 code:** the boundary test failed on the first run — `print_text` set `carried = filled - valid` but left the incomplete bytes at `buffer[valid..filled]` while the next iteration copied to `buffer[carried..]` and re-read from `buffer[..filled]`, so a sequence split across the boundary corrupted the buffer and answered `UserTextNotUtf8` for valid text. Fixed with `buffer.copy_within(valid..filled, 0)` before setting `carried`. No M0–M2 evidence caught it: no earlier test or integration case printed multi-byte text straddling a 128 B boundary. This is exactly the class of bug the plan's boundary test exists for.
- `docs/architecture/syscall-edge.md`: the `user_memory.rs` paragraph now states the fallible contract (validate-then-copy, no borrow leaves the adapter, `to_reg` mapping) and keeps the take_boxed zero-cell rule; the testability line no longer claims "plain locals" — `FakeUserMemory` is a leaked arena whose out-of-arena addresses answer `Err(InvalidAddress)`.
- `docs/rationale/user-memory-access.md` needed no M3 change: M2's rewrite already documents the copy contract and the mapping, and the carry sentence it makes is true after the `copy_within` fix.

Gate:

- `cargo test -p kernel -- --test-threads=1` — 765 passed; 0 failed (759 + 6 new). What it proves: every negative path the plan names answers the error it promises, and the print carry path works on both sides of a chunk boundary.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check` — `PASS m3-check exit=0 head=7ecf46d0e415 seconds=28 DIRTY-TREE` (dirty: edits uncommitted at run time; the pre-commit hook re-runs on the committed tree).
- Integration re-run after the carry fix, on the committed M3 head `189bb8d`: `PASS m3-test-x86_64 exit=0 head=189bb8d20145 seconds=265` and `PASS m3-test-x86_32 exit=0 head=189bb8d20145 seconds=273` — both logs show 2536 tests passed, 0 failed; boot-test 26 checkpoints / 0 failures on each arch. The carry fix changes production behaviour, so M3 re-proves both arches rather than leaning on V alone.

## V — merge evidence

- `bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify` — `PASS verify exit=0 head=9ad6e3b836e3 seconds=613`, clean tree, current head at run time. Log: 7608 tests passed, 0 failed across the gate, both arch builds, both integration suites; boot-test 26 checkpoints, 0 failures, **0 skipped** — verify builds the boot disks, so the `real-kernel-boot32`/`real-kernel-boot64` cases ran here where they skip in the `test` flow. Verdict line: `==> verify: gate, build, integration on every arch, and boot-test all green`.
- The commit that records this verdict is docs-only; the verdict belongs to head `9ad6e3b`, the only later delta is this evidence log.
- **Post-merge re-verify:** the merge of `origin/main` changed the kernel, invalidating the verdict above. `bash .claude/skills/xtask-verify/scripts/suite.sh verify-merge cargo xtask verify` — `PASS verify-merge exit=0 head=02e8d0c058ab seconds=676`, clean tree: 8103 tests passed, 0 failed across the gate, both arch builds and both integration suites (main's pipe, registry and Io tests included); boot-test 26 checkpoints, 0 failures, 0 skipped. Verdict line: `==> verify: gate, build, integration on every arch, and boot-test all green`. The commits after `02e8d0c` that record evidence are docs-only.
- **Review-round-1 re-verify:** the print replacement changed production behaviour. `bash .claude/skills/xtask-verify/scripts/suite.sh verify-review1 cargo xtask verify` — `PASS verify-review1 exit=0 head=444fea9dd64b seconds=658`, clean tree: 8106 tests passed, 0 failed across the gate, both arch builds and both integration suites; boot-test 26 checkpoints, 0 failures, 0 skipped. The commits after `444fea9` that record evidence are docs-only.
- **Review-round-2 re-verify:** the stale-carry fix and the error-code removal changed production behaviour. First attempt `verify-review2` died at 8 s with exit 143 (SIGTERM from outside the suite — all gate stages and the x86_32 build had passed; not a verdict). Re-run: `bash .claude/skills/xtask-verify/scripts/suite.sh verify-review2b cargo xtask verify` — `PASS verify-review2b exit=0 head=adaf5f30ee29 seconds=668`, clean tree: 8112 tests passed, 0 failed across the gate, both arch builds and both integration suites; boot-test 26 checkpoints, 0 failures, 0 skipped.
- **Review-round-3 re-verify:** the visibility change touches the kernel crate, so the evidence moved with it. `bash .claude/skills/xtask-verify/scripts/suite.sh verify-review3 cargo xtask verify` — `PASS verify-review3 exit=0 head=19654b51db59 seconds=657`, clean tree: 8112 tests passed, 0 failed across the gate, both arch builds and both integration suites; boot-test 26 checkpoints, 0 failures, 0 skipped. This is the current merge evidence; the commits after `19654b5` that record evidence are docs-only.
- x86_32 footprint observations: no new stack budget beyond the plan's 128 B print buffer (settled at M2 on both arches); the new heap budgets (`MAX_DATA_BYTES` payload/buffer, ≤ 32768-word port blocks) are the same magnitudes the borrow-based code implicitly allowed the manager and the port authority to touch. No latency observation was in the plan's scope; none recorded.

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Review fixes (round 1 — review of `af6e9f0`)

Five findings; all applied in one commit.

1. **Required — `Print` dropped the bytes of a `stdio::write` call.** `usrlib::stdio::write` sends raw bytes and ignores the result; `cat` reads in 4096-byte chunks, so a read boundary can split a code point, and the old error-on-invalid path lost the continuation fragment (and whole chunks of binary input). Fixed with the option the review named: `print_text` replaces each invalid sequence — including one truncated at end-of-input — with one `U+FFFD` and never fails on text, so no call loses bytes; a stateless `Print` cannot rejoin a split code point, so each fragment carries its own replacement char. New test `print_loses_nothing_when_a_code_point_splits_across_two_calls` reproduces the reviewer's exact two-call scenario; `print_answers_the_utf8_code_for_an_invalid_byte_and_a_truncated_tail` became `print_replaces_an_invalid_byte_and_a_truncated_tail_with_the_replacement_char`. `UserMemError::InvalidUtf8` is retired (never constructed); `ErrorCode::UserTextNotUtf8` stays in the treaty — removing it is a wire change — and is emitted by nothing. Docs updated in the same commit: `pipes.md` (the byte-exact claim now names the replacement), `user-memory-access.md`, `syscall-edge.md`.
2. **Note — the listing arms zero-fill bytes the encoder did not write.** No code change: copying only the written bytes needs a "bytes written" out of `system::ipc_registry`'s encoders — a `system` API change, stop-and-ask — and conforming readers are unaffected (usrlib passes zeroed buffers, reads only to `needed`). The merge entry that claimed unchanged observable behaviour is corrected above.
3. **Note — the zero-count port test pinned a fake-only behaviour.** The real `validate_block` refuses `raw_count == 0`; renamed to `port_blocks_with_a_zero_count_pin_only_the_edge_after_a_fake_grant` and the M0 entry corrected: the test covers the edge after a fake grant, not the authority's policy.
4. **Note — the IF=0 line claimed validation caps every length.** Corrected in the impl log **and in the code**: `print_text` now runs `validate_range` over the whole span before the first copy, so an overflowing range answers `UserPointerInvalid` before any output; the `syscall-edge.md` sentence is accurate for the whole span again.
5. **Note — `blob.clone()` is not cost-identical to `Vec::from`.** The M2 decision and the PR body now say two allocations plus a zeroing (bounded: the blob is ≤ 512 B), and why the clone stayed.

## Review fixes (round 2 — review of `ef64804`)

Four findings; all applied in one commit.

1. **Required — `print_text` printed extra `U+FFFD` after carrying a split code point.** The `error_len Some` arm advanced `pos` but left `carried` at its stale value, so a chunk that started with carried bytes and ended with an invalid sequence tripped the end-of-input check and printed one replacement char too many (the reviewer's 127 `a`s + `\xC3\xA9x\xFF` gave two `U+FFFD` for one invalid byte). Fixed by setting `carried = 0` on that path — every path that consumes the carried bytes now resets it; the parse position `pos`, not `carried`, gates the inner loop, so the reset is safe mid-buffer. New test `print_matches_the_lossy_conversion_across_a_chunk_boundary` compares the printed text with `String::from_utf8_lossy` for the reviewer's exact input.
2. **Required — `ErrorCode::UserTextNotUtf8` had no producer.** Removed per the review: the variant, its `from_code` arm and its `ALL_ERROR_CODES` entry (41 → 40). The plan approved two codes; `main` never had either, so removing this one before merge changes no value on `main` and no decision record is needed (the review's keep-option — a `docs/decisions/` record — does not apply). The M1 entry above is history; this section is the correction. `syscall-edge.md` and the PR body no longer claim the code exists.
3. **Note — the handler called `validate_range` directly, outside the trait.** The span check moved behind the adapter: `UserMemory::validate_span` is a trait method, `KernelUserMemory` delegates it to `validate_range` (which stays private) and `FakeUserMemory` adds its arena bound. The impl-log statements — `validate_range` private to `user_memory.rs`, no call site checks a range itself — are true again. New test `print_answers_the_pointer_code_for_a_span_that_overflows_before_any_output` pins the overflow answer with no output.
4. **Note — `stdio::write` is not byte-exact for valid text on the console.** `pipes.md` and the `AGENTS.md` invariant line now say only the pipe path is byte-exact: a code point split across two `Print` calls prints as two `U+FFFD` characters and the split code point's bytes do not reach the console as that code point; nothing is silently dropped.

## Review fixes (round 3 — review of `02ab790`)

One required finding; applied in one commit.

1. **Required — `validate_range` was still `pub(crate)` while the documents say it is private.** Round 2 moved the span check behind `UserMemory::validate_span` and reprieved the two impl-log statements, but the function itself kept the crate-wide visibility commit `444fea9` had given it. `pub(crate)` removed; nothing outside `user_memory.rs` calls the function (the test module reaches it as a descendant module), and `syscall-edge.md` plus the round-2 entry are true as written.
2. The review's checked list also noted the two `unsafe` tokens sit at lines 88 and 98, not the 87 and 97 the impl log and PR body give; both updated.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M2 | `.claude/skills/xtask-verify/scripts/quiet-host.sh:20` prints "awk: fatal: cannot use gawk builtin `load' as variable name" on every run under gawk (`awk -v load=...`); the verdict is still written, only the monitor line breaks | ENV-TRAP | 0
