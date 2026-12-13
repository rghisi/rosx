# Release profile size A/B — adopt `s` + fat LTO + strip only if the benchmarks allow it

> **Status:** planned (2026-12-13). Written against `main@d4d6b8c`. Nothing in this plan is built yet.
> **Origin:** a size sweep on `main@d4d6b8c` (both arches, 7 profile configurations) showed `opt-level = "s"` + `lto = "fat"` + `codegen-units = 1` cut the loaded kernel by about 20%, the 43 user apps by about 25% and the ROM by about 35%, and that the ELFs shipped in the ROM and on the boot disk still carry `.symtab`/`.strtab` (a further ~20% of file size). No speed, stack-depth, ISA-audit or functional evidence exists yet.
> **Evidence base:** `Cargo.toml` (`[profile.release]`: `panic = "abort"`, `opt-level = 2`, no LTO), `arch/x86_64/build.rs`, `xtask/src/bench_ab.rs`, `xtask/src/check_isa.rs`, `tests-integration/src/arch.rs`, `kernel/src/task_stack.rs`, `docs/decisions/bench-performance-authority.md`, `docs/todo/x86-32-kvm-bench-clock-nonuniform.md`, `docs/todo/replace-kernel-size-audit.md`, `docs/architecture/486-baseline.md`, `docs/architecture/boot-media-and-harness.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first. The measurements need a host with QEMU, `mtools` and `objdump`; the session that wrote this plan had none of them.

## Goal

A. Run an A/B performance comparison of two release profiles on both ports and decide from the numbers whether the new one causes a major regression. Profile A is today's: `opt-level = 2`, no LTO, 16 codegen units, no strip. Profile B is `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`.
B. Extend `cargo xtask bench-ab` to run the x86_32 port, so the same judge covers both arches.
C. If the A/B shows no major regression, adopt profile B in the root `Cargo.toml` in the same PR, with a decision record; prove it with the stack-depth re-measurement, `cargo xtask check` and a full `cargo xtask verify` on both arches.

Not changed: the ABI, `system/`, `protocol/*`, new `unsafe`, the 486 feature floor, the `panic = "abort"` strategy, and any third-party dependency.

## Today

Facts checked on `main@d4d6b8c` while writing the plan:

- The release profile is `panic = "abort"`, `opt-level = 2`, nothing else (`Cargo.toml`, `[profile.release]`). Both target JSONs already set `"panic-strategy": "abort"`.
- A sweep through `CARGO_PROFILE_RELEASE_OPT_LEVEL`, `_LTO` and `_CODEGEN_UNITS` environment variables (no repo change) built both ports in 34–41 s per configuration. Measured sizes, `main@d4d6b8c`, unstripped, bytes:

| port / config | kernel loaded (page-rounded `PT_LOAD`) | 43 apps stripped | 43 apps loaded | `rom.img` |
|---|---:|---:|---:|---:|
| x86_32 o2 (A) | 270,336 | 1,369,980 | 1,675,264 | 589,245 |
| x86_32 s + fat (B) | 217,088 | 1,016,556 | 1,339,392 | 384,449 |
| x86_64 o2 (A) | 331,776 | 1,419,800 | 1,671,168 | 612,721 |
| x86_64 s + fat (B) | 258,048 | 1,069,352 | 1,351,680 | 404,401 |

  For B, stripping takes the 9 ROM apps from 384,312 to 307,340 B on x86_32 and from 404,264 to 321,024 B on x86_64, and the x86_32 `KERNEL.ELF` from 202,724 to 144,192 B. `z` was larger than `s` on every measure and is not tried again.
- `cargo xtask bench-ab <elf-a> <elf-b>` compares two kernel ELFs only. It hardcodes `ROSX_ARCH=x86_64` (`xtask/src/bench_ab.rs`, `run_bench_round`) and `check_prerequisites` requires `target/boot64/stage1.bin`, `target/boot64/stage2-64.bin` and `target/rosx-user/release/bench`. The user apps always come from that one directory, so it measures the kernel's codegen with the apps held constant.
- Under KVM the x86_32 guest clock is non-uniform (`docs/todo/x86-32-kvm-bench-clock-nonuniform.md`); the working path is TCG, optionally with `ROSX_QEMU_ICOUNT=1`. `docs/decisions/bench-performance-authority.md` makes icount the determinism authority and KVM the real-timing authority, and refuses to compare records of different `icount` or `arch`.
- Task stacks are `STACK_WORDS` words, sized from watermark measurements: 8192 on x86_64 and 12288 on x86_32 (`docs/architecture/boot-media-and-harness.md`). `kernel/src/task_stack.rs` fills each stack with `STACK_WATERMARK` and keeps a `deep_watermark`.
- **Unverified:** that `strip = "symbols"` in `[profile.release]` works with the custom targets and `-Zbuild-std`. Settled at M0 by building both ports with `CARGO_PROFILE_RELEASE_STRIP=symbols`.
- **Unverified:** that `cargo xtask check-isa x86_32` passes on a stripped kernel. `check_isa.rs` shells out to `objdump`; whether it reads symbols is not known. Settled at M0.
- **Unverified:** that any loader or tool reads `.symtab` at run time (the kernel ELF loader, stage2, `init`'s ROM reader, the integration harness). Settled at M0 by booting a stripped build.
- **Unverified:** the speed of profile B. Settled at M2.
- **Unverified:** that fat LTO and `s` leave the 486 ISA audit and the kernel's `global_asm!` entry and exit paths intact. Settled at M3 and V.

## Design

**Two profiles, one comparison.** A is the committed profile; B is applied to a build through `CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_STRIP=symbols`, so the measurement needs no repo change. `RUSTFLAGS` must stay unset (`AGENTS.md`). The profile is adopted in `Cargo.toml` only at M4 (a build-policy choice, not a subsystem, trait, dependency or wire change, so `design-review` has nothing to add).

**The judge stays `bench-ab`.** It already alternates kernel order, records a noise floor per row, checks control rows, and takes `--accel` and `--icount`. M1 adds only an `--arch` flag:

- `--arch x86_64` is the default and behaves exactly as today.
- `--arch x86_32` sets `ROSX_ARCH=x86_32`, requires the 32-bit boot artifacts and the `rosx-i486-user` bench app in `check_prerequisites`, and refuses any accelerator but `tcg` (the KVM clock defect above), so the run refuses to guess.
- The per-arch values live next to the existing `tests-integration/src/arch.rs` mapping, not duplicated in `xtask`; xtask needs the same arch to path mapping as `ArchSpec` in `xtask/src/arch.rs`, which it already owns.

**What the A/B measures and what it does not.** `bench-ab` varies the kernel ELF and holds the user apps constant. That isolates the kernel's codegen (allocator, scheduler yield, syscall paths) and is the comparison the plan judges. App speed is covered only indirectly: the `bench` app itself is built once, with A. A second pass (M2, step 4) builds the apps with B and runs the same harness once per arch against the A kernel, to see whether the user side moves; it is reported, not judged by the floor, because `bench-ab` cannot swap the apps directory.

**Regression limit.** 5% (the `new-plan-step` default, confirmed by the maintainer). A row counts as a regression when its delta is worse than 5% and beyond its own floor. For each row over the limit, write `WARNING: threshold exceeded: ROW, ARCH, PERCENT (limit 5%)` next to the values in the impl file and in the PR description, and carry on; the reviewer decides in code review. A control-row drift over 3% invalidates the window (`CONTROL_DRIFT_LIMIT_PCT`): rerun it, do not report it.

**Decision at M4.** No row over the limit on either arch, stack depths within their budgets and `check` green means B is adopted. Any row over the limit on a hot path (allocator, yield, IPC) means the profile stays unchanged, the numbers are recorded and the PR ends at M3; the executor asks the maintainer instead of choosing.

## Milestones

### M0 — pin the behaviour and settle the unverified claims

On the unchanged tree (A), with the host tools present (`qemu-system-x86_64`, `qemu-system-i386`, `mtools`, `objdump`):

1. Record the A section sizes (`llvm-size -A`) and the stripped sizes for both kernels, the ROM apps and `rom.img`, in the impl file, with the head SHA and the exact build command. Do not claim attribution to a base (`docs/todo/replace-kernel-size-audit.md`).
2. Settle `strip`: build both ports with the four `CARGO_PROFILE_RELEASE_*` variables above and confirm the loadable segments are unchanged against the unstripped B build (`readelf -l`).
3. Settle the ISA audit: run `cargo xtask check-isa x86_32` against the stripped B kernel. Write the result either way; a failure here is a finding about the audit, fixed at its cause.
4. Settle run-time symbol use: boot the stripped B build on both ports to the shell prompt (`cargo xtask run x86_64` and `cargo xtask run x86_32`), and write what happened.
5. Run `bench-ab` A against A on x86_64 (`--accel tcg --icount --rounds 2`, plus the KVM variant if `/dev/kvm` is present) and record the floor and control drift. This is the noise baseline the M2 numbers are read against.

Gate: `cargo xtask check` green on the unchanged tree; every **Unverified:** item above with a recorded outcome in the impl file.

### M1 — `bench-ab --arch x86_32`

Files: `xtask/src/bench_ab.rs` (flag parsing, `check_prerequisites`, `run_bench_round`'s `ROSX_ARCH` env, the TCG-only refusal for x86_32, the usage string in `xtask/src/main.rs`). Unit tests in the same file's `#[cfg(test)]` module for: the default stays x86_64; `--arch x86_32` with `--accel kvm` is refused; the per-arch prerequisite paths; an unknown `--arch` is refused. No comments, no `#[allow]`, no new `unsafe`, no new dependency, no production item without a caller.

Gate: `cargo xtask check`; `cargo test -p xtask` shows the new tests; `cargo xtask bench-ab --arch x86_32 --accel kvm a b` exits 2 with the refusal message.

### M2 — run the A/B on both ports

1. Build kernel A and kernel B for each arch into separate, absolute-path copies (`cp` the release kernel out after each build, because the next build overwrites it): `cargo xtask build x86_64` and `cargo xtask build x86_32` once with the committed profile and once with the four B variables.
2. x86_64: `cargo xtask bench-ab --arch x86_64 --accel tcg --icount --rounds 2 <A> <B>` (exact verdict column), and, when `/dev/kvm` exists, `cargo xtask bench-ab --accel kvm <A> <B>` for real timing.
3. x86_32: `cargo xtask bench-ab --arch x86_32 --accel tcg --icount --rounds 2 <A> <B>`.
4. User side: rebuild the apps with B only (A kernel, B apps), run `cargo test -p tests-integration --test bench_baseline -- --ignored --test-threads=1 --nocapture` once per arch with `BENCH_RECORD=1 BENCH_RAW=1` and `ROSX_KERNEL_ELF` set to the A kernel, and compare against the A/A record from M0. Report the deltas; do not judge them by the floor.
5. Write the values, the commit SHA of each tree, and the percent difference against the baseline in the impl file and in the PR description. Add a `WARNING:` line per row over 5%.

Gate: the records exist under `target/bench-ab-records`, no control window is invalid, and every row over 5% carries its `WARNING:` line in the impl file.

### M3 — stack depth, layout and the ISA audit on B

1. Re-measure the task-stack watermark on B for the deepest known chain (the nested `vfsd`→`atad` format chain), on both ports, using `deep_watermark` the same way the original sizing did; record the depth in words next to `STACK_WORDS`.
2. Record the B section sizes and the stripped sizes the same way as M0, so the adopted numbers have section-level attribution.
3. Run `cargo xtask check-isa x86_32` and `cargo xtask check` against the B build.

Gate: watermark below `STACK_WORDS` on both ports with the margin written down; `cargo xtask check` green on B.

### M4 — adopt profile B

Only if M2 shows no row over the limit on a hot path and M3 passes; otherwise stop here and ask the maintainer.

Files: `Cargo.toml` (`[profile.release]` gains `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, replacing `opt-level = 2`); a record in `docs/decisions/` (`status: decided`, the M2 and M3 numbers, the rejected `z` and thin-LTO configurations and why, `revisit-when` a benchmark row regresses or a toolchain bump changes LTO behaviour); update the prose in `docs/architecture/kstatsd-and-rom.md` or `docs/architecture/boot-media-and-harness.md` only where it states an old size or the profile.

Gate: `cargo xtask check` green on the final tree; `cargo xtask build x86_64` and `cargo xtask build x86_32` produce the sizes recorded at M3.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head: the gate, the full integration suites on both arches and the boot-test. Write the verdict lines (suite, head SHA, exit code, elapsed seconds) in the impl file. A verdict belongs to the head it ran on; a push after it needs a new run.

## Out of scope

- The x86_64 `KERNEL.ELF` carries about 1 MiB of zero padding before its first segment (`-z max-page-size=0x100000` in `arch/x86_64/build.rs`; see `docs/decisions/x86-64-link-code-model-large.md`). It is tracked in `docs/todo/x86-64-kernel-elf-max-page-size-padding.md`.
- `opt-level = "z"` and thin LTO: measured larger or weaker than `s` + fat on every size measure, and not benchmarked here.
- An automated before/after size comparison: `docs/todo/replace-kernel-size-audit.md`.
- Merging the small `PT_LOAD` segments of user ELFs (page rounding costs about 65% over the loaded bytes): `docs/app-elf-size-investigation.md` is the starting point; not planned here.
