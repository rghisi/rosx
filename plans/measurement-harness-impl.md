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

### M1 — accelerator knob

Edits:

- New `tests-integration/src/accel.rs`: `Accel::{Kvm,Tcg}`, `requested()` reads `ROSX_QEMU_ACCEL` (empty/unset → `None`, any other value panics naming the rule), `kvm_usable()` probes `/dev/kvm` read-write, `effective()` resolves the unset case to the accelerator QEMU's own default would take. Unit tests cover the parse, the refusal and the resolution.
- `tests-integration/src/qemu.rs`: `spawn_capturing` refuses to start when `ROSX_QEMU_ACCEL=kvm` and `/dev/kvm` is not usable (panic naming the request and the refusal), appends `-accel <value>` when requested, and captures the full launch line into `QemuSession::qemu_cmdline()`.
- `tests-integration/src/bench_history.rs`: `Context` gains `accel` and `qemu_cmdline`; the record header is now **v4** with `# accel=` (the resolved accelerator) and `# qemu_cmdline=` (the full launch line); `accel` joins the comparable set, so `context_mismatches` refuses a record of another accelerator — including the old v3 records, which carry no `accel` key. `qemu_cmdline` stays non-comparable (tempdir paths differ per run).
- `tests-integration/tests/bench_baseline.rs`: the recorded context takes `qemu_cmdline` from the live session.
- Docs in the same commit: `docs/architecture/boot-media-and-harness.md` (the knob, the abort rule, the v4 header) and the `qemu-integration-debugging` skill (one step under "Set up a by-hand run").

Deviations and open choices:

- The knob lives in `tests-integration` (`spawn_capturing` is the one choke point every session flavor passes), so `arch/x86-runner` and `cargo xtask run` are untouched — the plan scopes the change to `tests-integration/`, `xtask/`, `apps/bench/`.
- The header version marker goes v3 → v4 because two fields were added; `parse_record` never validated the version, so the three existing v3 records still parse (and are now refused as baselines by the missing `accel` key, which is the intended refusal).
- "Hiding `/dev/kvm`" without root: user namespaces are blocked on this host and sudo needs a password, so the proof preloads an `LD_PRELOAD` shim (`/tmp/opencode/libkvmblackhole.so`, verified effective against Rust `std::fs::OpenOptions`) that fails `open`/`openat`/`open64`/`openat64` on `/dev/kvm` with `EACCES` for the test process. The harness abort path under test is the same one a truly hidden device takes.
- The gating record `benchmarks/bench-x86_64-20261210-231632.txt` was written by the KVM proof run and deleted after its header was quoted here: it is a proof artifact, not history, and leaving it as `latest_record` would pose it as the baseline for later milestones. Its header: `# rosx-bench-record v4`, `# accel=kvm`, `# qemu_cmdline=qemu-system-x86_64 … -accel kvm -monitor unix:… `, `# kernel_profile=custom`, `# git_commit=841841f`.

Gate:

- `cargo test -p tests-integration --lib` → `62 passed; 0 failed` (4 new accel tests, 1 new cross-accelerator refusal test, 1 new cmdline test; the two context-mismatch tests updated for the ninth comparable key).
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet check cargo xtask check` → `PASS check exit=0 head=841841fdae0b seconds=16`. The gate excludes `tests-integration`, so it proves the tree builds and every other crate's tests hold with the new module in place.
- `ROSX_QEMU_ACCEL=kvm` boot proof: `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs> ROSX_QEMU_ACCEL=kvm BENCH_RECORD=1 cargo test -p tests-integration --test bench_baseline -- --ignored --test-threads=1` via `run-suite.sh m1-kvm-record` → `PASS exit=0 seconds=163`. The session reached the shell prompt and ran the full bench sweep; the new record header says `accel=kvm` and its `qemu_cmdline` contains `-accel kvm`.
- Hidden-`/dev/kvm` abort proof: same command plus `LD_PRELOAD=/tmp/opencode/libkvmblackhole.so` via `run-suite.sh m1-kvm-hidden` → `FAIL exit=101 seconds=0`, panic `ROSX_QEMU_ACCEL=kvm was requested but /dev/kvm is not usable; the run aborts instead of falling back to another accelerator`. The `FAIL` verdict is the evidence: the run aborted at once, with no fallback and no boot.
- Default unchanged: `bash .claude/skills/xtask-verify/scripts/suite.sh test cargo xtask test` → `PASS test exit=0 head=841841fdae0b seconds=177`; every unit and integration suite green with the knob unset (no `-accel` passed; QEMU default).
- No new `unsafe` tokens; the new file `tests-integration/src/accel.rs` was `git add`ed before the gate so `check-style` surveyed it; no baseline change.

Commit: `ab560f5` — "Add the ROSX_QEMU_ACCEL knob and state the accelerator in every record", pushed to `claude/optimistic-davinci-c31pdi`.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | M0 gate names cargo xtask check, but check excludes tests-integration, so proving the new characterization tests needs the separate cargo test -p tests-integration --lib run | ENV-TRAP | low
M1 | the hidden-/dev/kvm abort proof needs root on this host (sudo wants a password, unprivileged user namespaces are blocked); proved it with an LD_PRELOAD shim that fails open/open64/openat/openat64 on /dev/kvm | ENV-TRAP | medium
