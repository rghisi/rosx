---
status: decided
date: 2026-12-16
revisit-when: the first non-x86 port starts (the RISC-V port), when the registry gains a second family and the placement question stops being theoretical
---

# The runner-core and runner-registry crates stay directly under `arch/`

## Question

PR #222 added `arch/runner-core` (the `PlatformFacts` / `PlatformRunner` /
`SessionSpec` contract) and `arch/runner-registry` (the one name → runner
mapping) directly under `arch/`. PR #221 moved every x86 directory under
`arch/x86/`, so `arch/` now holds one directory per architecture family plus
these two family-agnostic crates. Where should the two crates live?

## Chosen

Keep them directly under `arch/` for now (PR #221's review round 1 recorded
this, and the maintainer confirmed it on 2026-12-16: "keep it as is for now
and revisit in another opportunity"). The family rule in `AGENTS.md` and
`docs/architecture/boot-media-and-harness.md` carries the qualification:
family code lives under `arch/<family>/`, family-agnostic platform crates sit
directly under `arch/`.

## Alternatives

- **`arch/generic/`** — rejected: it reads as "the generic family", colliding
  with the `<family>-generic` convention (`arch/x86/x86-generic/` is x86's
  family-shared crate), and a catch-all directory weakens the family rule.
- **A top-level `runner/` subsystem directory** (`runner/core`,
  `runner/registry`, the `fs/core` precedent) with each family's runner
  staying under `arch/<family>/<family>-runner` — the shape the analysis of
  2026-12-16 found most consistent: the contract and the routing table are
  harness plumbing, not platform knowledge, while the facts tables and the
  qemu knowledge are. Rejected for now only because #222 had just merged and
  the placement question is cheaper to settle once a second family exists to
  test the shape against.

## Consequences

- `arch/` holds families plus these two crates; the qualified rule in
  `AGENTS.md` and `docs/architecture/boot-media-and-harness.md` is the live
  contract, so a new family follows it without moving these crates.
- The coupling the two 2026-12-13 todos recorded is resolved by M1 of
  `plans/riscv64-virt-port.md` (the todo files are deleted with it): the
  boot-medium resolution (`resolve_boot_medium`, `interactive_data_disks`) and
  the device capabilities (`supports`, `Capability`) live in the
  `PlatformRunner` treaty. What M1 did **not** do is move the chain-boot disk
  builder: `runner-registry` re-exports `x86_runner::chain`, so the builder
  kit is still x86 code — the registry hides the name, it does not remove the
  coupling. The remaining work (the builder behind the runner or behind an
  x86-only crate) is tracked in
  `docs/todo/boot-disk-builder-is-x86-specific.md`, and what stays
  x86-specific on purpose is the builder orchestration in `xtask` (app
  roster, ROM, stage-chain ISA audits) until a direct-kernel platform's build
  flow is its first non-x86 caller.
- When the revisit trigger fires, the decision is expected to weigh the
  top-level `runner/` shape above, the `Nic::Ne2kIsa`/`Ne2kPci` leak into
  `runner-core` (harness vocabulary that absorbed one family's devices), and
  the rename cost landing on #222's fresh paths.

## Revisit (2026-12-19, M3 of `plans/riscv64-virt-port.md`)

The trigger fired: the registry gained its second family. `arch/riscv/`
follows the family rule — `riscv-generic` and `riscv-runner` sit under it,
the two family-agnostic crates stay directly under `arch/`, and nothing had
to move for the second family to register. The chosen default survived its
test; the decision is settled at "stay". The top-level `runner/` alternative
and the `Nic` leak stay recorded above should a third family or a harness
vocabulary change ever reopen the question.
