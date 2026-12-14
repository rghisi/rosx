---
status: open
date: 2026-12-12
revisit-when: S4 or S5 shows that cross-crate calls into the arch crate need inlining that `opt-level = 2` without LTO does not give
---

# LTO for the release profile

## Question

The release profile has no LTO (`Cargo.toml`). Does static dispatch across the kernel/arch crate boundary need it?

## Chosen

No LTO. The Platform route monomorphizes inside the arch crate, so generics inline without it.

## Alternatives

- LTO or `codegen-units = 1`: needed only for the link-time seam route of S5. It changes kernel size and codegen on the 486 baseline and must be measured on both arches.

## Consequences

No build-profile change in `plans/static-dispatch-platform-v2.md` unless this record is revisited; reopening is a maintainer call. Re-created from the PR #216 text.