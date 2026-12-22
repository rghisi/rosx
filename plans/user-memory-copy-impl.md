# UserMemory fallible copy-in/copy-out — implementation evidence log

Parent document: `plans/user-memory-copy.md`. Base: `main@1f6812f`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 characterisation scope: the plan names eight areas; existing tests already pin `send_message`, `load_elf`, the futures out-pointers and the rom out-pointer, so M0 added four tests only for the uncovered gaps. Reason: pinning what is not yet pinned; duplicating green tests adds no evidence.
- The plan's first **Unverified:** (stack headroom for the 128 B `process::print` copy buffer) stays open; it is settled at M2 with `cargo xtask test` on both arches, as the plan says.

## Milestones

### M0 — pin the behaviour

Edits (no production code changed):

- `kernel/src/syscall/process.rs`: `print_passes_zero_length_and_multibyte_text_through_unchanged` — pins that `Print` forwards exactly what `read_str` returns (empty string for `len: 0`, multi-byte UTF-8 unchanged) and answers 0.
- `kernel/src/syscall/ipc.rs`: `write_data_forwards_a_zero_length_payload` — pins that `len: 0` reaches `IpcHost::write_data` as an empty payload and the token is packed.
- `kernel/src/syscall/ipc.rs`: `read_data_answers_a_host_error_and_leaves_the_destination_untouched` — pins that a host error answers its `ErrorCode` and the user destination keeps its bytes.
- `kernel/src/syscall/port.rs`: `port_blocks_with_a_zero_count_authorize_and_move_no_words` — pins that `raw_count: 0` authorizes, performs the word call with an empty slice, answers 0 and writes nothing.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
