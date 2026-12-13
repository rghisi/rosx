---
priority: normal
date: 2026-12-13
trigger: the next change to arch/x86_64/build.rs or arch/x86_64/linker.ld, or a boot-time measurement of KERNEL.ELF read cost on x86_64
---

# x86_64 KERNEL.ELF carries about 1 MiB of zero padding

`arch/x86_64/build.rs` links with `-z max-page-size=0x100000`. The kernel sits at `0xFFFF800000100000`, so `lld` keeps each segment's file offset congruent to its address modulo 1 MiB and places the first `PT_LOAD` at file offset `0x100000`. Measured on `main@d4d6b8c` (release, `s` + fat LTO): the file is 1,289,648 B, of which only 137 bytes in the first 1 MiB are non-zero (the ELF and program headers); the loadable content is about 163 KB of code and rodata, 15 KB of data and 70 KB of bss. The x86_32 port links at `1M` with 4 KiB alignment, puts its first segment at `0x1000`, and has no such gap.

The flag came in with `docs/decisions/x86-64-link-code-model-large.md`, which says it "keeps VMA−LMA a constant 2 MiB-aligned offset". That concerns the mapping, not the file layout, so the padding looks like a side effect, but no one has checked that nothing depends on the 1 MiB alignment.

Check, then fix at the cause: whether `-z max-page-size=0x1000` (or removing the flag) keeps every `PT_LOAD` at `p_paddr = p_vaddr - 0xFFFF800000000000`, passes the `lm-smoke` and `real-kernel-boot64` boot-test rows, and lets stage2's ELF loader read only the file bytes it needs. The stage2 loader reads `KERNEL.ELF` from the FAT volume through the BIOS, so the padding may cost boot time on slow IDE hardware.

Out of scope of `plans/release-profile-size-ab.md`.
