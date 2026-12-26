# The x86_64 RELA relocation write

## Why this is hard

`apply_relocation` writes one relocated word into the loaded image through a
raw pointer. The RELA table describes where a patch goes; it cannot type-check
the target, and a wrong offset is a wild write into kernel memory.

## Invariants relied on

- The ELF loader validates the image before any relocation runs and guarantees
  that `offset` is within the loaded image and points to a location that the
  RELA entry intends to patch.
- Only `R_X86_64_RELATIVE` entries are patched: the low 32 bits of `info`
  carry the relocation type, and the patched value is `base + addend`.

## What breaks if changed

A stale or out-of-image `offset` becomes a wild write with no MMU containment
at this roadmap step; the kernel's memory invariants no longer hold.

## Evidence

The kernel ELF unit tests (`cargo test -p kernel`) cover the relocation path;
every boot applies the relocations of the ROM programs and the loaded apps.

## Status

verified
