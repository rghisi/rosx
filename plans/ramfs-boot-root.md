# RAM-disk root — ramfs mounted at boot and populated from the ROM

> **Status:** planned (2026-12-18). Written against `main@5b94486`. Nothing in this plan is built yet.
> **Origin:** the RISC-V port feasibility study (QEMU `virt`). A machine without a block device driver must still reach a shell with every app available. The work lands on x86_64 first, so the RISC-V port consumes proven code.
> **Evidence base:** `apps/vfsd/src/fs.rs`, `fs/ramfs`, `fs/core/src/engine.rs`, `system/src/boot_plan.rs`, `apps/init/src/main.rs`, `docs/architecture/{vfs,fs-engines,boot-plan,kstatsd-and-rom}.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. `vfsd` mounts a `ramfs` volume with no block device: `Mount { device: "ram", dir }` creates a fresh in-memory volume.
B. `init` runs a recipe script stored in the ROM: `conf` accepts a `rom:` source and two new verbs, `mkdir <path>` and `copy rom:<name> <dest>`, fill the volume from the ROM.
C. `xtask` generates the recipe (`unpack.recipe`) when it packs a ROM, from the app-to-directory map it already holds for the FAT boot disk. A boot plan can then be `run rom:mount ram /`, `conf rom:unpack.recipe`, `handoff /bin/shell`.
D. x86_64 integration tests prove the three pieces, so the RISC-V port (and any diskless platform) reuses them.

Approved by the maintainer (2026-12-18): the reserved device name `ram` in the `Mount` request, and the `system::boot_plan` grammar additions. The `Mount` wire format is unchanged. No new `unsafe`, no 486 floor change. The shipped x86 boot plans keep their disk root.

## Today

- `MountedEngine` has `Rxfs` and `Fat` arms only (`apps/vfsd/src/fs.rs`). `ramfs::FileSystem` already implements the full `Engine` treaty and no daemon uses it.
- `mount_device` always goes through `blockd`. A device cannot be mounted twice (`device_busy`).
- `init` reads the ROM through `RomView` and releases it at the end. `conf <path>` accepts a VFS path only (`parse_step`: `Program::Vfs`). `MAX_CONF_BYTES` is 4096.
- The ROM never enters the VFS; `init` is its only user-space reader (`docs/architecture/kstatsd-and-rom.md`).
- **Unverified:** `ramfs` copes with ELF-sized files written through the VFS wire and with `vfsd`'s per-request limits. Settled at M1 by a unit test and at M4 on the real daemon.

## Design

- **Ram arm.** `MountedEngine::Ram(ramfs::FileSystem)`, with `MountHandle::Ram` and `MountMetadata::Ram`. Dispatch, routing and Busy guards stay engine-blind (`docs/architecture/vfs.md`).
- **Reserved device `ram`.** `mount_device` handles it before any `blockd` call. Each such mount owns a fresh `ramfs`. The `device_busy` and "device already mounted" rules do not apply to it, and `format ram` is refused as `Unsupported`.
- **Recipe is a conf script.** `unpack.recipe` is a ROM entry whose lines use the plan grammar. Directory knowledge moves from run time to build time: `xtask` writes the recipe from `system::boot_disk::APP_DIRECTORIES`, so `init` and `system` hold no directory table of their own.
- **ROM stays `init`-only.** `copy` is an `init` step: it reads the entry through the already-mapped `RomView` and writes through the typed VFS client.
- **Failure policy.** A failing `mkdir` or `copy` logs and continues, like every other step.
- **Cost.** ROM bytes and ramfs bytes coexist until `init` releases the ROM. The x86_32 port keeps its disk root and pays nothing.

## Milestones

### M0 — pin the behaviour
Unit tests that pass on the unchanged code: `ramfs` file round-trip at ELF size, `parse_step` rejects `conf rom:x` today, `Mount` with an unknown device answers the block error.
Gate: `cargo test -p ramfs -p vfs-protocol -p system`, `cargo test -p vfsd`.

### M1 — `vfsd` mounts a ramfs
Add the `Ram` arms and the `ram` device in `mount_device`; refuse `format ram`; unit tests over the fake store. Update `docs/architecture/vfs.md` and `fs-engines.md`.
Gate: `cargo test -p vfsd`; `cargo xtask check`.

### M2 — plan grammar and `init`
`system::boot_plan`: `conf` takes a `rom:` source, new verbs `mkdir` and `copy`; `apps/init` executes them; the conf size cap gets its own limit for ROM sources. Update `docs/architecture/boot-plan.md`.
Gate: `cargo test -p system`, `cargo test -p init`; `cargo xtask check`.

### M3 — `xtask` writes the recipe
The ROM packer emits `unpack.recipe` for a ROM roster that carries more than the bootstrap set.
Gate: `cargo test -p xtask`; `cargo xtask check`.

### M4 — x86_64 integration
A case mounts `ram` at `/tmp`, writes and reads a file; a second boots a plan whose root is `ram` and populated from the recipe, then runs a shipped app.
Gate: the two cases through `xtask-verify`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- The RISC-V port itself (`docs/todo/` entry to be written when its plan starts).
- Persisting the ramfs, or syncing it to a block device.
- Changing the shipped x86 boot plans' disk root.
