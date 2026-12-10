# Measurement harness — implementation evidence log

Parent document: `plans/measurement-harness.md`. Base: `main@de9a630`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0: the characterization tests live in the existing `#[cfg(test)]` module of `tests-integration/src/bench_history.rs` (test scaffolding stays with the unit under test, per `AGENTS.md`). No production code changed.
- M0: `cargo xtask check` runs `cargo test --workspace --exclude tests-integration` (`xtask/src/main.rs` `check_command`), so the new tests are proven by a separate `cargo test -p tests-integration --lib` run in addition to the gate.

## Milestones

### M0 — pin the behaviour

Characterization tests added to `tests-integration/src/bench_history.rs` (test module only; production code unchanged):

- `compare_flags_only_drops_strictly_beyond_tolerance_pct` — a drop of exactly `tolerance_pct` is clean; one point past flags (`-21%` at tolerance 20).
- `compare_tolerances_of_100_and_above_never_flag` — tolerance is clamped by `min(100)`; a 99% drop passes at tolerance 100 or 150.
- `round_trip_preserves_identities_with_spaces_and_equals` — render then parse preserves identities with spaces and `=` tokens.
- `parse_record_skips_rows_whose_value_is_not_a_number` — a non-numeric `ops_per_sec` value drops the row silently.
- `non_comparable_context_fields_never_report_mismatches` — `recorded_at_utc` and `git_commit` are not comparable; differing values are not flagged.
- `latest_record_selects_by_filename_without_reading_the_record` — a later-named file with garbage content is still selected: the picker never reads a header.
- `latest_record_never_selects_another_arch_record` — the hardcoded `bench-x86_64-` prefix is the only arch guard.

First **Unverified** settled — can `latest_record` cross accelerators or arches:

- **Accelerator: yes.** `latest_record` (`bench_history.rs`) picks the lexicographically last name matching `bench-x86_64-*.txt` and never opens the file. The v3 record header has no accelerator field: `kvm_available` is only the host's `/dev/kvm` presence and `virtualization` is the host's virtualization kind (`systemd-detect-virt`). Since the launch passes no accelerator flag (below), a KVM run and a TCG run produce records that differ only by timestamp, and `context_mismatches`' eight comparable keys cannot see an accelerator change.
- **Arch: confined by filename only.** `RECORD_PREFIX` is hardcoded to `bench-x86_64-`, so records under another arch's name are never picked; nothing validates a picked record against the current arch beyond that filename.

QEMU launch site (gate item):

- Command assembly: `qemu_command` in `arch/x86-runner/src/lib.rs` — boot-disk `-drive`/`-device`, `-debugcon stdio`, `-no-reboot`, `-display none` (headless), `-cpu 486` on x86_32. **No accelerator argument is passed anywhere**, so QEMU picks kvm when `/dev/kvm` is usable and tcg otherwise, silently.
- Callers: `session_command` and `spawn_with_master_disk` in `tests-integration/src/qemu.rs` call it with `Arch::current().boot()` and `LaunchMode::Headless`; `QemuSession::spawn_capturing` in the same file spawns the process and appends `-monitor unix:<tmp>/monitor.sock,server=on,wait=off -serial none -parallel none`.
- `xtask/tcgprof/execlog-shim.sh` can inject `-accel kvm|tcg` through a PATH shim, but it is a profiler tool, not a knob.

Gate, on the tree with the new tests:

- `cargo test -p tests-integration --lib` → `55 passed; 0 failed` (includes the 7 new tests) on unchanged production code.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=2281bf6a4b14 seconds=114`. `DIRTY-TREE` is expected: the gate ran against the uncommitted test change, which is the tree it had to prove.
- No new `unsafe` tokens; no new files; no baseline change.

Commit: `07917fe` — "Pin the bench-record behaviour with characterization tests", pushed to `claude/optimistic-davinci-c31pdi`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | M0 gate names cargo xtask check, but check excludes tests-integration, so proving the new characterization tests needs the separate cargo test -p tests-integration --lib run | ENV-TRAP | low
