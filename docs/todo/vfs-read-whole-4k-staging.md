---
priority: low
date: 2026-12-30
trigger: a boot-time read budget, or a psx large-file read that must beat one seek per two blocks
---

# `Vfs::read_whole` still caps each read at 4096 bytes

`protocol/vfs/src/client.rs`'s `read_whole` now preallocates the image and reads
directly into its unfilled slices; it no longer has a staging buffer. It still
passes at most `DATA_READ_CHUNK_BYTES = 4096` to `VfsFile::read`, so large-file
reads retain the shape where each block-read RPC carries two data blocks
(4096 / 2048). Callers reading large files can therefore pay one drive seek per
two blocks: on psx that is init's boot hand-off (the shell ELF — ~35 count=2
seeks at boot, ~31 ms per seek at single speed), ted's open path and fsbench's
`read_whole` phase.

The shell's launch path no longer rides this shape: M5 of
`plans/psx-cdrom-root.md` sized its buffer from the file length
(`apps/shell/src/launcher.rs`), collapsing the 70-block shell ELF from 36
count=2 RPCs to 4 count=32 batches and cutting launch wall time 35–42%. The
shared client's remaining 4096-byte per-read cap is shared by every arch and
wants its own measurement.

`read_whole` already holds the size (it computes the filled range from
`entity.size`), so sizing the next read from `entity.size` — or raising
`DATA_READ_CHUNK_BYTES` — is within reach; `VfsFile::read` already caps
requests at `wire::RPC_MAX_DATA_BYTES` (64 KiB), so the wire format does not
change either way. Re-measure with the psx boot cadence capture (LoggingCDROM):
the ~35 count=2 hand-off seeks should collapse.
