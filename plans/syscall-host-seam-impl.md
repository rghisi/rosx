# Syscall host seam — implementation evidence log

Parent document: `plans/syscall-host-seam.md`. Base: `main@08ff6c7`. Running log of every milestone gate: what was run, what it printed, what it proved. Fill in the host and toolchain line when the work starts.

Host: Linux x86_64, 4 cores. Toolchain: nightly per `rust-toolchain.toml` (`rustc 1.101.0-nightly (0abfedbc7 2026-10-02)`).

## Decisions taken

- M0 keeps `#[cfg(not(test))]` on the five arms that read `Kernel::port_io`/`port_pool` (the spike's only compile blockers) and adds a `#[cfg(test)] Ok(_) => 0` arm so the match stays exhaustive without them. The M3 `port` commit removes these last walls. Reason: the plan commits only what passes the gate, and moving the fields is the port domain's own step.
- `install_stub_kernel` in `kernel.rs`'s `#[cfg(test)]` module became `pub(crate)` so the syscall tests can drive `handle_syscall` through the same stub kernel the kernel tests use. Test scaffolding stays under `cfg(test)`.

## Milestones

### M0 — what blocks the syscall file under test

Spike: deleted all 21 `#[cfg(not(test))]` attributes from `syscall.rs` and ran `cargo test -p kernel --lib --no-run`. Result: exactly five compile errors, all E0609 — four reads of `kernel().port_io` (`PortIn`, `PortOut`, `PortInBlock`, `PortOutBlock`) and one of `kernel().port_pool` (`PortAcquire`). Nothing else blocks: `print`, `kprintln!`, `services()`, `platform::interrupt`, `crate::rom`, the task helpers and `take_kernel_box` all compile under `cfg(test)`.

Why `port_io`/`port_pool` are `cfg(not(test))` (the plan's unverified claim): a chain of two commits, neither a design choice. `83b068d` wrapped the syscall file in `cfg(not(test))` "to fix pre-existing test compilation issues" (its message). Long after, `78f65ed` (#137, the zero-warning policy) gated the two `Kernel` fields because their only reader was the already-gated syscall file, so they were dead fields under `cfg(test)`. The gating is circular bookkeeping, not a constraint: the fields are plain `&'static` trait-object/slice references and accept any stub; the concrete `PortIo` implementation lives in `arch/x86-generic`, outside the kernel crate. The M3 `port` commit gives the port domain a host, which breaks the circle and lets the fields lose their gating.

Characterisation tests: 20 tests in `kernel/src/syscall.rs`'s new `#[cfg(test)] mod tests`, calling the real `handle_syscall` through the stub kernel. They pin: unknown number → `0`; `Now` → the cpu clock; `Alloc`/`Dealloc` round trip through group-byte accounting; malformed layouts → `0`; `IsFutureCompleted` for untokenized/absent/live/completed handles (absent reads completed — `unwrap_or(true)`); `WaitFuture` untokenized → `0`, on a waitset → `WaitsetLeafRequired`, of a completed plain future → `0`; `WaitsetCreate`/`Attach`/`Detach`/`Drop` happy paths and every error mapping, including the trap that `Attach` judges the child before the parent and forbids waitset nesting; `Kill` untokenized/absent → `TaskKillTargetTerminated`; `LoadElf` with a null ELF cell → `u64::MAX as usize`. Arms that block, diverge or print (`Sleep`, `Spawn`, `Yield`, `Exit`, `Print`, `WaitsetWait`, `Ipc*`, `Rom*`, `LoadElf` past the null check) are left to the M3 fake hosts.

- `cargo test -p kernel --lib -- --test-threads=1` → `test result: ok. 582 passed; 0 failed`.
- `cargo xtask check > m0-gate.log 2>&1; echo $?` → `0`, tail: `==> check: all stages green`.

### M1 — futures report their own result

### M2 — the `UserMemory` port

(`unsafe` baseline before and after)

### M3 — domain split

(one entry per domain commit: tests added, gate output)

### M4 — documentation

### V — merge evidence

(`cargo xtask verify` command, exit code, log path, stage list, per-arch results; release kernel size before and after, both arches)

## Friction log

Format: `<step> | <event> | <CAUSE-CLASS> | <cost>`. Cause classes: `.opencode/skills/retro/references/cause-classes.md`.
