# RosX - Agent Context Document

> **Purpose:** compact context for AI coding agents. Long design prose lives in `docs/architecture/`; this file keeps orientation, commands, invariants and the working rules.

## Purpose and platform status

**RosX** is a learning/hobby OS in Rust (edition 2024, nightly, minimal assembly), aiming at diverse hardware and a multi-purpose OS that can eventually run network applications. Scope today: scheduling, interrupts, IPC, ELF user space, block/VFS/filesystem stack, an Ethernet/ARP/IP stack.

- **x86_64** — bootstrap platform, complete.
- **x86_64-mmu** — twin port on page tables its kernel owns (`arch/x86/x86_64-mmu/`); runs the same app binaries and the same integration suite as x86_64; roadmap step R1 (`plans/mmu-roadmap.md`).
- **x86_32** — complete (custom BIOS chain on the unified boot disk, `arch/x86/x86_32/`); 486-class hardware is a maintained baseline.
- **RISC-V** — `riscv64` boots on QEMU `virt` under OpenSBI to the shell: S-mode kernel, ramfs root unpacked from the ROM, UART input via `uartd`; no block device, no NIC. `riscv32` boots the same machine shape with the 32-bit mechanisms (two-word tick state, 128-byte trap frame, `DT_RELA` relocation). `arch/riscv/` holds `riscv-generic` (the family-shared crate: FDT, SBI, CSR, PLIC, tick, memmap, virt board facts), `riscv-generic-kernel` (the shared kernel crate both ports link: board facts, PLIC controller, ELF arch, clock, timer wiring, CPU, trap, boot — split from `riscv-generic` by who may link them), `riscv-runner` and the `riscv64`/`riscv32` kernel crates; invariants — `docs/architecture/riscv64-virt.md`, `docs/architecture/riscv32-virt.md`.
- **MIPS (PSX)** — the PlayStation port on the pinned PCSX-Redux emulator (`arch/mips/`): boots to the shell over SIO1 with 8 MiB of dev memory, from the read-only ISO9660 CD-ROM mounted at `/` (ramfs at `/tmp`; the ROM carries only the bootstrap set); no NIC; every claim is an emulator claim. Invariants — `docs/architecture/psx.md`.
- **ARM, m68k** — future; no `arch/` directories yet.

x86_64 is the starting point due to tooling, not the focus: keep `kernel/` portable. The workspace layout is `Cargo.toml` plus the directory names (`kernel`, `system`, `usrlib`, `protocol/*`, `fs/*`, `arch/<family>/*`, `apps/*`).

`arch/` holds one directory per architecture family: every port of a family lives under `arch/<family>/` (all x86 ports under `arch/x86/` today), and the family-shared crate — the code that is not bit-width-specific — is named `<family>-generic` (`arch/x86/x86-generic/`). A new family follows the same shape: its code, target specs and boot chain go under `arch/<family>/`, its shared crate is `<family>-generic`. RISC-V is the documented exception: `arch/riscv/` holds two shared crates split by who may link them — `riscv-generic` (machine primitives, no `kernel` dependency) and `riscv-generic-kernel` (the kernel-side code both ports link; `docs/decisions/riscv-generic-kernel-is-the-shared-kernel-crate.md`). Family-agnostic platform crates sit directly under `arch/`, not inside a family directory: today `arch/runner-core` (the platform treaty) and `arch/runner-registry` (the name → runner mapping).

## Commands

```bash
cargo xtask check                    # THE GATE: check-style, check-arch, check-isa, build surfaces, unit tests (QEMU integration excluded — use cargo xtask test)
cargo xtask verify                   # MERGE EVIDENCE: gate + integration on x86_64 and x86_64-mmu; CI is the final gate
cargo xtask verify all               # gate + integration on every port + boot-test
cargo xtask build [x86_64|x86_32]    # apps + ROM + kernel + boot artifacts (FAT boot disk needs mtools)
cargo xtask run [x86_64|x86_32]      # boot QEMU to the shell prompt
cargo xtask test [--skip-integration]
bash .claude/skills/xtask-verify/scripts/suite.sh verify-container bash xtask/container/run.sh cargo xtask verify
bash xtask/container/run.sh [--kvm] [--limit <count>] <command...>
cargo xtask decisions                # open decisions and every todo, by priority
cargo xtask install-hooks            # git pre-commit hook running the gate
```

- `cargo xtask help` lists every subcommand; CI recipes are in `.github/workflows/ci.yml` and `build-artifacts.yml`.
- Integration tests: `cargo xtask test` builds the release kernel and sets `ROSX_KERNEL_ELF`; by hand, `ROSX_KERNEL_ELF=<prebuilt release kernel — absolute path> cargo test -p tests-integration -- --test-threads=1` (add `ROSX_ARCH=x86_32` for the 32-bit port). With neither variable set the harness fails loudly; `ROSX_QEMU_PROFILE=dev|release` is the explicit opt-in to a harness-built kernel. Host runs are serialized and wait for a quiet host. The Podman wrapper gives each run a separate `target-container`, caches and network and applies a labelled container limit; `suite.sh` detects it and skips the host quiet wait. For a failed container suite, `rerun-failed.sh <name> --arch <arch> --container` reads the host log and reruns through the wrapper with `target-container` artifacts.
- Unit tests: `cargo test -p kernel -- --test-threads=1`, `cargo test -p rxfs`, `cargo test -p usrlib`.
- `cargo build --workspace` is intentionally unsupported: bare-metal bins and PIE apps cannot compile for the host.
- Boot media, QEMU wiring and harness facts: `docs/architecture/boot-media-and-harness.md`.

## Invariants (index)

Each line links the file holding the detail; every file starts with its own invariants.

- `kernel/` is platform-agnostic and `no_std`, depends only on `system`; all hardware goes through HAL traits (`Cpu`, `ElfArch`, `PortIo`). — `docs/architecture/scheduling-and-interrupts.md`
- Kernel code runs with IF=0; interrupt state changes only through `mask_interrupts()`/`IrqCell`, the named boundaries `Kernel::start` and `idle_entry`, and the arch entry/exit asm; level-triggered IRQ lines stay masked until the driver calls `IrqClear`; `Kernel::maybe_resched()` is the only forced context-switch site; `[IRQGUARD]` must stay silent. — `docs/architecture/scheduling-and-interrupts.md`
- Futures and IPC are notification-driven; the kernel never interprets IPC payloads. — `docs/architecture/ipc-and-futures.md`
- `handle_syscall` only routes; `decode` is pure; the `UserMemory` adapter owns user-address dereferences and the `hosts.rs` structs own the `kernel()`/`services()` calls. — `docs/architecture/syscall-edge.md`
- A task's exit status rides its completion future; future slots are owned by loaded-image groups and swept with the group, and a dying task's own futures and connections are reaped on both `Exit` and `Kill`. — `docs/architecture/exit-status-and-ownership.md`
- User memory is owned by loaded-image groups; task stacks are not freed by group reclaim. — `docs/architecture/memory.md`
- The ELF image and argv are group-owned, loaded eagerly at the load call; the kernel retains no ELF bytes after a load. — `docs/architecture/memory.md`
- Boot is plan-driven by the per-port `init.cfg` the kernel hands `init` as its only argument; failure policy is log-and-continue. — `docs/architecture/boot-plan.md`
- Block devices come only from `blockd`; the ATA face is a diagnostic sharp knife; I/O windows — port or memory — are won through `IoAcquire` over the one `IO_POOL` whose entry names the space; the probe's DrivePresent rule (`!BSY && !DRDY` = nothing attached) is judged only while waiting for DRQ — during reset/select a present drive reads the same and must not be refused. — `docs/architecture/disk-and-blockd.md`
- `vfsd` owns no storage and speaks the `Engine` treaty; the mount table is the root. — `docs/architecture/vfs.md`; engines — `docs/architecture/fs-engines.md`
- Ethernet lives in `ne2kd`, L3 in `ipd`; pushed data handles stay parked until read. — `docs/architecture/network-and-ip.md`
- Input policy lives in `inputd`, device semantics in driver daemons. — `docs/architecture/input.md`
- `kstatsd` is kernel-hosted; the ROM is never a VFS volume, and the ROM is not embedded in the kernel — it ships as `INITRD.BIN` on the boot volume and the kernel boots its `init` from it, and `init` releases the ROM's RAM after bootstrap. — `docs/architecture/kstatsd-and-rom.md`
- Kernel pipes live in `kpiped` (kernel-hosted, `kstatsd`'s pattern); the wire contract lives only in `system::pipe`; parking and waking stay inside the pure `PipeTable`, a freed slot's generation bumps so a stale id fails closed, and a failed reply send is the only kernel-side peer-death notice; `usrlib::stdio::write` is the raw output entry that `cat` and `wc` ride — only the pipe path is byte-exact, the console `Print` replaces invalid UTF-8 with `U+FFFD`. — `docs/architecture/pipes.md`
- Futex waiters are group-scoped, FIFO and notification-driven; wake, cancellation, task death and group release all remove the waiter through the future registry. — `docs/architecture/futex-and-locks.md`
- Shell semantics. — `docs/architecture/shell.md`
- Memory models: a port picks its model at compile time (`Platform::Memory`); `kernel/` defines the `MemoryModel` trait, names no implementation, and holds no `cfg(feature` — `check-modes` fails on any. — `docs/architecture/memory-models.md`
- Every CLI app with more than one argument or option, and every daemon, answers `help`; the system must be usable without a manual. — `docs/architecture/cli-help.md`
- `ted` is a disk app that saves by delete-then-recreate. — `docs/architecture/text-editor.md`
- Before changing a subsystem, a trait boundary, a crate dependency or a wire format, read the design-review checklist. — `docs/architecture/design-review-checklist.md`
- x86_32 stays on the 486 baseline: pinned feature floor, no FP, no `cpuid`, atomics of at most 32 bits. — `docs/architecture/486-baseline.md`; hardware checklist — `docs/architecture/real-hardware-x86_32.md`
- The riscv64 port runs one hart in S-mode under OpenSBI: the FDT is authoritative for RAM and the initrd, `ebreak` is the syscall edge, console output is the SBI legacy putchar while input is `uartd` over the 16550, and `RomMap` assumes the flat address space. — `docs/architecture/riscv64-virt.md`
- The riscv32 port runs the same machine shape with 32-bit mechanisms: the 64-bit clock state lives as high/low `AtomicU32` words read with a high-low-high retry (`AtomicU64` fails `check-style` under `arch/riscv/riscv32/`), the trap frame is 128 bytes with `sepc` and SPP in the last two slots, ELF32 images relocate through `DT_RELA`/`DT_RELASZ`, and `ebreak` advances `sepc` by 4 or 2 by the trapped instruction's low bits. — `docs/architecture/riscv32-virt.md`
- The psx port runs on the pinned PCSX-Redux emulator only: the MIPS-I kernel packs as one PS-EXE at `0x8001_0000` with the ROM behind `.bss`; build flags are correctness flags — kernel atomics are lowered and correct only with IF=0, user `ll`/`sc` are emulated through the coprocessor-unusable exception (the handler takes it only when `CE` is 0); console output is the kernel writing SIO1, input is `sio1d` polling `SR.RXRDY`; 8 MiB dev memory is the emulator's ceiling, so every claim is an emulator claim. — `docs/architecture/psx.md`

## Architecture principles (who owns what)

- **Domain knowledge is owned by the allocating subsystem.** A kernel resource's identity, layout and validity rules live with the subsystem that allocates and validates it; OS policy never lives in infrastructure crates.
- **The kernel is the single authority on invariants.** Validation happens once, kernel-side; user space carries opaque tokens and neither re-checks nor duplicates kernel invariants.
- **The shared treaty holds the contract, not the mechanism.** `system` holds numbers and layouts only.
- **Translation lives at the boundaries.** The kernel edge encodes domain to wire; the user edge decodes wire to user view.
- **User-visible APIs expose no kernel internals.** Debug aids are kernel-side and never part of the ABI.

## Code style (judgement-based)

- Prefer safe Rust; `unsafe` only when unavoidable (hardware access, inline assembly), in the smallest possible blocks behind safe wrappers.
- Hardware abstraction: platform code goes in `arch/<family>/<platform>/`; family-shared code that is not bit-width-specific goes in the family's `<family>-generic` crate (`arch/x86/x86-generic/`); code shared by the ports of one architecture goes in that architecture's `<architecture>-generic` crate (`arch/x86/x86_64-generic/`); use traits (`Cpu` is the reference).
- No test-only production surface: every production item has a non-test caller; test scaffolding lives in the `#[cfg(test)]` module of the unit under test; production API with no caller is deleted.
- Subsystems are pluggable by trait at boot time (scheduling already is: `SchedulingAlgorithm` via `Platform::Algorithm`); memory models are selected per port at compile time (`Platform::Memory`), `kernel/` defines the trait and names no implementation.
- Write unit tests for every kernel module (`kernel/src/scheduler/mlfq_strategy.rs` is the model); verify behaviour in QEMU where a unit test cannot.
- Follow standard Rust conventions, small focused functions, type safety over raw integers and pointers, descriptive names.
- Every CLI app with more than one argument or option, and every daemon, ships a `usrlib::help` spec and answers `help` (and `help <subcommand>` when it has subcommands); only `help`, spelled exactly so, is recognised. A required-argument app prints its help when called bare; an app with a meaningful default keeps it. The system must be usable without a manual.
- `kernel/` allows no third-party crates, only the workspace crate `system`.

## Rules enforced by `cargo xtask check`

- **Comments:** none, except a short (at most 6 lines) `///`/`//!` on an item containing `unsafe`/`asm!`/`global_asm!` (or an `unsafe fn`/`unsafe impl`) that links its `docs/rationale/<slug>.md`; assembly keeps its register and calling-convention comments. The exception is a permission, not a duty. Today's comments are frozen in `xtask/style-baseline.txt`, which only ratchets down.
- **`#[allow]`** is banned; use `#[expect(lint, reason = "...")]` and never without the maintainer's approval for that specific case. The existing `#[allow]` attributes are baselined.
- **`unsafe`** counts per crate are baselined (the count includes `#[cfg(test)]` code); raising a count needs a record in `docs/decisions/`.
- **Mask-call rule:** a `.disable_interrupts(`, `.enable_interrupts(` or `.are_interrupts_enabled(` call, or a `Cpu::`-prefixed call of the same names, in `kernel/src` outside `xtask/irq-mask-allowlist.txt` fails `check-style`. The rule scans test code too.
- **Final newline:** every tracked non-empty file ends with a newline; a file with a NUL byte in its first 8000 bytes counts as binary (git's sniff) and is exempt, as is an empty file.
- **Test code follows the production rules:** each rule in this list applies to `#[cfg(test)]` code. A test gets no exemption.
- **No modes in `kernel/`:** a `cfg`, `cfg!` or `cfg_attr` predicate naming the `feature` key anywhere under `kernel/src` fails `check-modes`; comments and strings do not count, and a `cfg_attr`'s second argument may still carry `feature(...)` declarations.
- Further rules fail with a message that names the rule: dependency arrows and the 486 feature floor (`xtask/arch-rules.txt`), 32-bit hazards, handle kind guards, warnings as errors and the 486 ISA audit.
- `RUSTFLAGS` in the environment replaces the user-target rustflags that carry `linker.ld`; never export it when building user ELFs.

## Autonomy

- Proceed without asking whenever a choice is covered by a written invariant, a gate, or an existing pattern in the repo.
- Commit per small, reviewable step when `cargo xtask check` is green, and push to the working branch. A commit message carries no prefix, except a plan's step name on that plan's step commits (`M1: pin the behaviour`): `plan-table.sh` reads subjects only, so the step name belongs in the subject. Never create a PR unless asked.
- Plan work follows the `new-plan-step` skill: the plan and impl files, the benchmark recording rule, and the `retro` step-end report. A lesson changing rules or docs is a proposal that lands only after approval, in its own commit.
- Stop and ask only for: breaking an invariant or the architecture principles; new third-party dependencies; ABI or wire changes in `system` or `protocol/*`; widening the 486 feature floor; claims that need hardware evidence; deleting user data or history; anything outward-facing beyond the working branch.
- Gate failures are fixed at the cause; never skip, loosen or quarantine a gate to get green.
- PR descriptions follow `.github/pull_request_template.md` through the `pr-description` skill; creating the PR stays a manual, user-requested act.

## Decision log

- A choice not needed now becomes a file in `docs/decisions/` (descriptive kebab-case name, `status: open`, a `revisit-when` trigger; see its README); work continues on the chosen default.
- Work noticed but out of scope becomes a file in `docs/todo/`; delete it in the commit that completes the work.
- Raising a gate baseline needs a decision record in the same commit; the `unsafe` ratchet is the only one that rises. Each new `unsafe` token, in production code or in test code, is recorded with its reason in the plan's impl file and in the PR description. Load `record-unsafe-or-baseline-raise` for the steps.
- Design rationale for one piece of low-level code goes in `docs/rationale/`.

## Toolchain notes

- `rust-toolchain.toml` pins **nightly** with `rust-src`; custom targets live in `arch/x86/x86_64/` (`rosx.json`, `rosx-user.json`), `arch/x86/x86_64-mmu/` (`rosx-mmu.json`; the user target is x86_64's `rosx-user.json`), `arch/x86/x86_32/` (`rosx-i486.json`, `rosx-i486-user.json`) and `arch/riscv/` (`riscv64/rosx-riscv64.json`, `riscv64/rosx-riscv64-user.json`, `riscv32/rosx-riscv32.json`, `riscv32/rosx-riscv32-user.json`).
- No bootimage and no carrier: the x86 arches chain-boot the unified disk that `arch/x86/x86-runner` packs from `arch/x86/x86-bootloader`'s stage1/stage2 (per-arch stage2 flavor), attached at IDE index 0 with `bootindex=1`; the riscv ports chain-boot nothing — QEMU's `virt` machine loads OpenSBI itself and the runner hands the kernel ELF over as `-kernel` with the ROM as `-initrd`.
- `gh pr edit` fails on `rghisi/rosx` with a GraphQL error; the `pr-description` and `pr-review` skills post through `gh api` (`-F body=@<file>`; `-f` posts the literal `@<file>`). `pr-review-check` uses GraphQL to resolve review threads.
- A shuffled kernel unit run is `cargo xtask kernel-shuffle <seed>`. `--test-threads=1` is a precondition for the kernel unit suite, which changes shared statics.
- check-style surveys `git ls-files`: untracked files are invisible to it, so `git add` a new file before editing `xtask/style-baseline.txt` — an unstaged file makes the count read as a drop (baseline > actual → 'ratchet it down').
- A long suite (`cargo xtask verify`, an integration run) started as a background shell command carries no explicit timeout: a timeout SIGTERMs the run mid-flight and its verdict is then refused INCOMPLETE, costing a full rerun (`plans/memory-request-purpose-impl.md`, V).
- Taking over a PR starts with `new-plan-step`'s `resume.sh <PR>`: the session worktree can open on a stale detached HEAD where the plan file does not exist.
- **A behaviour or size claim names the check that pins it, and that check runs against the real entity the claim is about.** A fake host's canned answer is not evidence of the real host, and a size number without section-level attribution goes stale under codegen layout shifts; both misses arrived as review rounds (`plans/group-memory-port-impl.md` REVIEW-R3, `plans/syscall-host-seam-impl.md` review 4805326900).
- **A plan's milestone boundaries must not cut across a gate-enforced invariant, and a gate does not wait for a post-approval proposal.** Before finalising boundaries, list the per-commit gates the plan's milestones will trip — `check-style` requires every `docs/architecture/` file to be linked from the AGENTS index in the same commit that adds it, and a build that packs the ROM needs a compiling user-target roster — and pull each gate-enforced fragment into the earliest milestone that triggers it (`plans/riscv32-virt-port-impl.md` M0/M1 usrlib stub, M4 AGENTS link; the same shape recurs in `plans/irq-mask-standardization-impl.md` M0).
- The pinned PCSX-Redux maps its working RAM as `/dev/shm/pcsx-redux-wram-<pid>`; a session the harness kills leaks the file, and a full tmpfs SIGBUSes every later psx session on first touch — the runner's `prepare` removes dead-PID files before each session, and a psx suite timing out with empty output says to check `df -h /dev/shm` first (`plans/irq-lines-per-port-impl.md`, V).

## Skills

Skills live in `.claude/skills/<name>/`. Both Claude Code (`/<name>`) and OpenCode (`@<name>` in a prompt) read them. Load the skill before the task it names.

- `xtask-verify` — before `cargo xtask test` or `verify`, before you cite a suite result, and when an integration case fails. A verdict comes from the log files and belongs to the head it ran on; truncated output means the suite never ran. Container runs use `suite.sh ... bash xtask/container/run.sh ...`; `rerun-failed.sh --container` uses the host log and container artifacts.
- `record-unsafe-or-baseline-raise` — before you add or remove an `unsafe` token, a comment, a doc comment on an unsafe item or a lint attribute, and when `check-style` reports a baseline change.
- `design-review` — before you change a subsystem, a trait boundary, a crate dependency or a wire format, and again before you commit; it finds the architecture docs and checklist sections that apply.
- `pr-description` — when you write or refresh a PR body, and after you push more commits to a PR; `update-pr.sh` checks the body against the commits.
- `pr-review` — only when the user asks for a PR review (`@pr-review <PR>` or `/pr-review <PR>`); it posts one `COMMENT` review.
- `pr-review-check` — only when the user asks to address a PR review (`@pr-review-check <PR>`); it commits, pushes, updates the PR, replies to inline comments and resolves their threads.
- `qemu-integration-debugging` — before you run the integration suites or boot QEMU by hand, and when a boot looks silent or an x86_32 run fails at once; `ROSX_KERNEL_ELF` must be an absolute path.
- `plan-feature` — only when the user asks to plan a feature (`@plan-feature <description>`); it discusses without code, then commits the plan and its empty evidence log and opens the plan PR.
- `execute-plan` — only when the user asks to take over a plan PR (`@execute-plan <PR>`); it runs the plan milestone by milestone and never merges.
- `new-plan-step` — when you write a plan, start, resume or finish a plan step, and each time a benchmark runs.
- `retro` — at the end of every plan step, and for a retro review.
