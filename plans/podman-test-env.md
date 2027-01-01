# Podman test environment — isolated local test runs

> **Status:** planned (2027-01-01). Written against `main@2134318`. Nothing in this plan is built yet.
> **Origin:** development tasks on one machine share the network, `/dev/shm` and the CPU, so their test runs interfere, and `xtask-verify` allows one suite at a time.
> **Evidence base:** `rust-toolchain.toml`, `arch/mips/psx-runner/src/lib.rs`, `tests-integration/tests/*.rs`, `xtask/src/check_style.rs`, `.claude/skills/xtask-verify/`, `.github/workflows/ci.yml`, trial `podman run` commands listed under Today.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. Run the gate and the test suites in a Podman container with pinned tools.

B. Let tasks in separate git worktrees test at the same time without interfering.

Podman is optional: every command keeps working directly on the host. No change to CI, the ABI, `system/`, `protocol/*`, `kernel/`, `unsafe` counts or the 486 floor. No new Rust dependency. Podman becomes a supported host tool.

## Today

- The network tests use fixed multicast addresses (`tests-integration/tests/{arp_watch,ne2k_watch,ne2k_smoke,ip_inject,ip_arp_retry,ipc_listing}.rs`), so two runs on one host can see each other's frames.
- `cargo xtask` and the harness use `target/` under the worktree. `check-style` and `check-modes` call `git ls-files`.
- `rust-toolchain.toml` pins a nightly with `rust-src` and `llvm-tools-preview`.
- The psx runner pins PCSX-Redux in `PINNED_URL`, `PINNED_SHA256` and `APPIMAGE_MEMBER`, downloads it into `target/tools`, and takes an extracted install from `ROSX_PCSX_REDUX`. CI reads the three constants from that file.
- `quiet-host.sh` looks for `qemu-system-x86` and `xtask` processes and for a load at or above half the cores.

Trials on 2027-01-01, in a cloud container, as root, Podman 4.9.3:

- `podman run` of `ubuntu:24.04` and `ubuntu:26.04` works. `/dev/shm` inside is 63 MB.
- `apt` works inside `ubuntu:26.04`, which offers QEMU 10.2.1 and `mtools` 4.0.49.

**Unverified:**

- The x86_64 suite passes in a container, and its time against the host. M0.
- Two containers do not see each other's multicast frames, and the multicast tests pass inside one. M0.
- Rootless Podman with `--userns=keep-id`. M0, on the maintainer's machine.
- PCSX-Redux runs in the image, and which libraries it needs. M0.
- `--device /dev/kvm`. M0, on a host that has it.
- The image size. An estimate is 1.5 GB, of which the Rust toolchain is about 900 MB. M1.

## Design

### Image — `xtask/container/Containerfile`

- Base `ubuntu:26.04`, which CI's `ubuntu-latest` also is (comment in `.github/workflows/ci.yml`).
- Tools only: the pinned toolchain read from `rust-toolchain.toml`, a C linker, `git`, `curl`, `unzip`, `mtools`, `qemu-system-x86`, `qemu-system-riscv`, and the extracted PCSX-Redux with `ROSX_PCSX_REDUX` set to it.
- The PCSX-Redux URL, checksum and member name are build arguments that the wrapper reads from `arch/mips/psx-runner/src/lib.rs`. The `Containerfile` holds no copy of them.
- The tag is `rosx-test:<hash>`, over the `Containerfile`, `rust-toolchain.toml` and the three pin values.

### Wrapper — `bash xtask/container/run.sh [--kvm] [--slots <count>] <command...>`

A shell script, so the host needs Podman and `git` only.

- Builds the image when the tag is absent.
- Mounts the worktree at its host path, so absolute paths such as `ROSX_KERNEL_ELF` mean the same thing inside.
- Mounts `<worktree>/target-container` on `<worktree>/target`. Host and container builds never share output. `target-container` goes in `.gitignore`.
- Mounts the shared git directory (`git rev-parse --git-common-dir`) read-only at its host path. A linked worktree cannot run `git ls-files` without it.
- Shares named volumes for the Cargo registry and git caches only, so they do not hide the toolchain.
- Runs rootless with `--userns=keep-id`.
- Passes `/dev/kvm` only with `--kvm`. Without it, every run uses TCG.
- Passes `ROSX_*` variables through.

### Slots

The wrapper takes one of `count` `flock` locks in a host directory shared by all worktrees of the user, and waits when none is free. The default `count` is half the cores, at least 1. Each container gets `--cpus` of cores divided by `count`. The wrapper prints the slot it took and any wait. Runs that do not use the wrapper are not counted.

### Verdicts

`suite.sh` stays on the host and wraps the wrapper:
`bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet <name> bash xtask/container/run.sh cargo xtask verify`.
The slot limit replaces the quiet-host wait for container runs. Host runs keep the quiet-host rule.

## Milestones

### M0 — trial

With a throwaway `Containerfile` in the scratch directory, settle every **Unverified:** claim but the image size. Record in the impl log: the x86_64 suite on host and in a container with per-case times; two containers that run the x86_64 suite at once; the psx boot case. If the suite does not pass in a container, or two runs interfere, stop and report to the maintainer.

Gate: the recorded results; `git status --short` shows no source change.

### M1 — the image

Add `xtask/container/Containerfile` and the script that computes the tag and builds.

Gate: a build from an empty Podman store succeeds; the impl log has the size and build time; `podman run <tag> cargo --version` prints the pinned nightly; a changed pin value gives a new tag; `cargo xtask check` passes.

### M2 — the wrapper

Add `xtask/container/run.sh` with the mounts, variables and slots. Add `target-container` to `.gitignore`.

Gate: `run.sh cargo xtask check` passes in a linked worktree; two worktrees run `run.sh cargo xtask verify` at once and both pass, with times in the impl log; with `--slots 1` the second run waits and says so; `git status --short` is clean afterwards; `cargo xtask check` passes on the host.

### M3 — rules and docs

Update `.claude/skills/xtask-verify/SKILL.md`, `.claude/skills/qemu-integration-debugging/SKILL.md`, `SKILLS.md`, `README.md` and `AGENTS.md`: how to run in a container, and that "one suite at a time" applies to host runs. Say how `rerun-failed.sh` is used through the wrapper.

Gate: `cargo xtask check` passes.

### V — merge evidence

One default `cargo xtask verify` run inside the container, through `suite.sh`, on the final head.

## Out of scope

- CI on the same image, in a follow-up PR: `docs/todo/use-the-test-image-in-ci.md`.
- Running several ports at once inside one `verify` run: `docs/todo/verify-run-ports-in-parallel.md`.
- Unique multicast addresses for host runs: `docs/todo/unique-multicast-addresses-for-host-runs.md`.
