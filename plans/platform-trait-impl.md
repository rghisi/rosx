# Platform trait replaces KConfig — implementation evidence log

Parent document: `plans/platform-trait.md`. Base: `main@d4d6b8c`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Unsafe baseline is 381, not 382** (plan said 382). The plan was written against `main@d4d6b8c`; main merged #223 and #225 afterwards, which moved the baseline. The plan text is corrected in the M0 commit; the M1 ratchet is 381 → 380. Maintainer approved (M0 question, 2026-12-14).
- **The bench judge is the bench-ab default (TCG with icount), not `--accel kvm`** (plan said KVM). `docs/decisions/bench-ab-icount-is-the-default-judge.md` (merged in #225 after the plan was written) makes TCG+icount the default judge; KVM is the real-timing column. The plan text is corrected in the M0 commit. The budget limit (`max(A/A floor, 3 %)`) is unchanged; the A/A floor is re-measured on the default judge in M0, so the comparison stays self-consistent. Maintainer approved (M0 question, 2026-12-14).

## Milestones

### M0 — pin the behaviour

Claim settlement (each with the plan's command, run on head `0ffaa4c`):

- `kernel/src/kconfig.rs` holds `KConfig { cpu, elf_arch, port_io, port_pool, scheduler_factory }` with `&'static dyn` fields and `unsafe impl Sync`: **confirmed** (`cat kernel/src/kconfig.rs`).
- Each arch `main.rs` builds one `static KCONFIG` and calls `Kernel::new(&KCONFIG)`: **confirmed** (`grep -n "KCONFIG\|Kernel::new" arch/*/src/main.rs` — `arch/x86_32/src/main.rs:15,52`, `arch/x86_64/src/main.rs:43,67`).
- `Kernel::new` reads the fields and builds the scheduler with `(kconfig.scheduler_factory)(ports)`: **confirmed** (`sed -n 50,100p kernel/src/kernel.rs`).
- The kernel `unsafe` baseline: **differs — 381, not 382** (`grep "unsafe kernel" xtask/style-baseline.txt`). Plan corrected, see Decisions taken.
- Docs naming `KConfig`: `AGENTS.md`, `docs/architecture/disk-and-blockd.md`, `docs/architecture/scheduling-and-interrupts.md` plus historical `plans/*.md` logs (out of scope): **confirmed** (`grep -rln KConfig . --include=*.md --include=*.rs`).

Baselines (host: Linux x86_64, 4 cores, rustc 1.101.0-nightly, QEMU 10.2.1):

- `cargo xtask build x86_64` and `cargo xtask build x86_32`, release, on head `0ffaa4c` + the M0 plan edits (code identical to `0ffaa4c`). Baseline ELFs preserved at absolute paths `/tmp/opencode/rosx-m0-baseline/kernel-x86_64` and `/tmp/opencode/rosx-m0-baseline/kernel-x86_32`.
- `size -A` baselines: x86_64 `.text` **225 657 B** (`.rodata` 9 989, `.data` 8 216, `.got` 1 296, `.bss` 70 344, Total 315 502); x86_32 `.text` **177 819 B** (`.rodata` 8 153, `.data` 4 552, `.bss` 67 964, Total 258 788). Files: `/tmp/opencode/rosx-m0-baseline/size-x86_64.txt`, `size-x86_32.txt`.
- Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → **PASS exit=0 head=0ffaa4c 34 s** (DIRTY-TREE: the M0 plan edits were uncommitted at run time; the tree's code is identical to `0ffaa4c`).

A/A floor (M0 step 3), judge = bench-ab default **TCG with icount**, `cargo xtask bench-ab --rounds 3 <elf> <elf>` on the baseline x86_64 ELF, run twice (`/tmp/opencode/rosx-m0-baseline/aa-bench.log`, both `RUN1-EXIT=0`/`RUN2-EXIT=0`, window valid, controls drift 0.9 % of the 3 % limit both runs). Floor % per kernel-entry row, the wider of the two runs; M2's limit is `max(floor, 3 %)`:

| row | floor % |
|---|---|
| `yield shape=voluntary` | 2.2 |
| `alloc size=4097` | 2.5 |
| `alloc size=8192` | 1.7 |
| `alloc size=16384` | 1.7 |
| `alloc size=32768` | 1.7 |
| `alloc size=65536` | 1.7 |
| `alloc size=131072` | 1.9 |
| `alloc size=262144` | 1.7 |
| `alloc size=524288` | 2.2 |
| `alloc size=1048576` | 2.2 |
| `alloc size=2097152` | 1.9 |
| `alloc size=4194304` | 1.9 |
| `alloc_cached size=4097` | 1.9 |
| `alloc_cached size=8192` | 2.6 |
| `alloc_cached size=16384` | 1.6 |
| `alloc_cached size=32768` | 2.6 |
| `alloc_cached size=65536` | 2.1 |
| `alloc_cached size=131072` | 2.1 |
| `alloc_cached size=262144` | 1.8 |
| `alloc_cached size=524288` | 2.2 |
| `alloc_cached size=1048576` | 1.8 |
| `alloc_cached size=2097152` | 1.8 |
| `alloc_cached size=4194304` | 1.8 |
| `alloc_churn shape=mixed band=256-1024` | 1.9 |

Every floor is at most 2.6 %, so every M2 limit is exactly 3.0 % (`max(floor, 3 %)`). All 46 rows read `within floor` in both A/A runs; the largest deltas were 0.9 %. x86_32 performance is not measured (bench-ab is x86_64-only; the plan lists it as out of scope).

What it proves: the baseline kernel is self-consistent under the default judge, the floors are tight enough that a 3 % miss in M2 is a real signal, and the M0 gate is green.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | plan's unsafe baseline (382) and bench judge (--accel kvm) were stale against merged main; M0 question round needed | STALE-DOC | one user question round, ~5 min
M0 | two A/A bench-ab runs take ~1h50m of wall clock (12 icount boots at ~9 min) | TASK | blocking evidence; no safe parallel option on a shared target/
