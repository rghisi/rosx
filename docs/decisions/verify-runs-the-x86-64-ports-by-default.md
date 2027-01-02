---
status: decided
date: 2027-01-01
revisit-when: a break in a port that `verify` did not run reaches `main`, or `verify` runs ports in parallel
---

# `verify` runs the x86_64 ports by default

## Question

`cargo xtask verify` ran all six ports one after another, about 40 minutes of integration suites in CI time. Which ports must the local merge evidence run?

## Chosen

`x86_64` and `x86_64-mmu`. The caller adds other ports or the boot test when the change calls for it (`plans/verify-port-selection.md`). CI runs every port and is the final gate.

## Alternatives

- Also `riscv64` and `riscv32` by default. Proposed because they cost about 75 s and cover 32-bit and non-x86; the maintainer kept the default to the two x86_64 ports.
- Keep every port and run them in parallel. Deferred: `docs/todo/verify-run-ports-in-parallel.md`.
- Pick ports from the diff. Rejected for now: a wrong mapping hides a port with no sign.

## Consequences

A break in `x86_32`, `riscv64`, `riscv32`, `psx` or the boot chain can first show in CI, after the push. CI blocks a merge only when `main` requires its checks.
