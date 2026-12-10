#!/usr/bin/env python3
# Aggregate a QEMU TCG exec-log capture (xtask/tcgprof) into guest work per
# syscall operation.
#
#   nm -S KERNEL.ELF | awk '($3=="t"||$3=="T") && $2 ~ /^[0-9a-f]+$/ \
#     {print $1, $2, $4}' | sort > syms.txt
#   execlog-report.py RAW.GZ SYMS.TXT ENTRY-HEX [ENTRY-HEX ...]
#
# ENTRY-HEX is the start address of a function entered exactly once per
# syscall (the arch syscall-entry handler; nm shows it as `syscall_handler`
# in the arch crate). Its execution count is the operation count, so
# calibration differences between runs cancel and the comparison is
# work-per-op, not session totals.
#
# The log holds, per executed translation block (TB), a line
#   Trace <n>: 0xHOST [cs_base/GUEST_PC/...]
# and, at translation time, an `IN:` block giving the guest start PC and an
# `OBJD-T:` line whose hex object is the TB's guest bytes. First sighting of
# a host TB pointer links it to the pending guest PC and length; every Trace
# line is one execution. Guest bytes executed = sum over TBs of
# executions x TB byte length.
import bisect
import gzip
import re
import sys


def load_syms(path):
    syms = []
    for line in open(path):
        start, size, name = line.split()
        syms.append((int(start, 16), int(size, 16), name))
    syms.sort()
    return syms


def analyze(raw_path, syms):
    starts = [s[0] for s in syms]
    tpc, tlen, execs = {}, {}, {}
    ppc, pbytes, in_block = 0, 0, 0
    trace_re = re.compile(r"^Trace \d+: (0x[0-9a-f]+) \[")
    pc_line = re.compile(r"^0x([0-9a-f]+):")
    with gzip.open(raw_path, "rt", errors="replace") as log:
        for line in log:
            if line.startswith("IN:"):
                in_block = 1
                continue
            if in_block == 1:
                hit = pc_line.match(line)
                if hit:
                    ppc = int(hit.group(1), 16)
                    in_block = 2
                continue
            if in_block == 2 and line.startswith("OBJD-T:"):
                pbytes = len(line.split()[1]) // 2
                in_block = 0
                continue
            hit = trace_re.match(line)
            if hit:
                ptr = hit.group(1)
                if ptr not in tpc:
                    tpc[ptr] = ppc
                    tlen[ptr] = pbytes
                execs[ptr] = execs.get(ptr, 0) + 1
    per_pc = {}
    total_bytes = 0
    for ptr, count in execs.items():
        per_pc[tpc[ptr]] = per_pc.get(tpc[ptr], 0) + count
        total_bytes += count * tlen[ptr]
    return total_bytes, sum(execs.values()), per_pc


def find_sym(syms, starts, pc):
    i = bisect.bisect_right(starts, pc) - 1
    if i >= 0 and pc < syms[i][0] + syms[i][1]:
        return syms[i][2]
    return None


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    raw_path, sym_path, entries = sys.argv[1], sys.argv[2], sys.argv[3:]
    syms = load_syms(sym_path)
    starts = [s[0] for s in syms]
    total_bytes, total_execs, per_pc = analyze(raw_path, syms)
    print(f"{raw_path}: total_execs={total_execs} total_bytes={total_bytes}")
    for entry in entries:
        addr = int(entry, 16)
        ops = per_pc.get(addr, 0)
        name = find_sym(syms, starts, addr) or "?"
        if ops == 0:
            print(f"anchor {addr:x} ({name}): 0 executions - wrong address?")
            continue
        print(
            f"anchor {addr:x} ({name}): ops={ops} "
            f"execs_per_op={total_execs / ops:.1f} bytes_per_op={total_bytes / ops:.1f}"
        )


if __name__ == "__main__":
    main()
