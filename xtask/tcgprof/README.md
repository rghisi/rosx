# tcgprof — TCG exec-log profiler for kernel-entry work measurement

Measures *guest work per syscall operation* for a kernel ELF under QEMU TCG,
and proves KVM ran when `ROSX_QEMU_ACCEL=kvm` is used (under KVM the exec log
stays empty). Used by `plans/static-dispatch-platform-impl.md` (Review round 1
and round 2) for the kernel-entry regression; the recovery duty is
`docs/todo/recover-kernel-entry-regression.md`.

## Files

- `execlog-shim.sh` — PATH shim around `qemu-system-x86_64`/`qemu-system-i386`
  (modes and variables in its header comment).
- `execlog-report.py` — aggregate a capture into execs/op and bytes/op
  (usage in its header comment).

## Recipe

```bash
# one-time setup
mkdir -p $HOME/tcgprof-bin
ln -sf $PWD/xtask/tcgprof/execlog-shim.sh $HOME/tcgprof-bin/qemu-system-x86_64
ln -sf $PWD/xtask/tcgprof/execlog-shim.sh $HOME/tcgprof-bin/qemu-system-i386
chmod +x xtask/tcgprof/execlog-shim.sh
PATH=$HOME/tcgprof-bin:$PATH

# symbol ranges for the kernel under test
nm -S target/rosx/release/rosx \
  | awk '($3=="t"||$3=="T") && $2 ~ /^[0-9a-f]+$/ {print $1, $2, $4}' | sort > syms.txt

# one workload capture (any harness command; example: a one-shot integration
# test that boots to the shell and runs `bench yield`, kept out of the tree —
# write it under tests-integration/tests/ when you need it)
export ROSX_KERNEL_ELF=/abs/path/to/rosx          # absolute (AGENTS.md)
export ROSX_RAW_CAP=/tmp/raw-kernel.gz
ROSX_ARCH=x86_64 cargo test -p tests-integration --test profile_yield_tmp \
  -- --ignored --test-threads=1 --nocapture        # note iterations= printed

# syscall entry points (exactly one execution per syscall op): in the arch
# crate's `syscall_handler` — the `nm` line named `syscall_handler` in the
# arch main-crate symbols (the ~50 B entry stub).
python3 xtask/tcgprof/execlog-report.py $ROSX_RAW_CAP syms.txt ENTRY-HEX
```

## Anchor method

Session totals are not comparable across boots (shell rendering, kstatsd,
calibration all differ per session). The **operation count is anchored on the
executions of the syscall-entry handler's first instruction** — entered
exactly once per syscall — so `total_bytes / ops` and
`total_execs / ops` compare two kernels run under the same bench command
even when calibration chose different iteration counts. Background bytes
(boot, shell) add the same absolute count to both sessions; the ratio
comparison is conservative toward "the newer kernel does more work".

## Caveats

- Timing under this shim is meaningless (log + gzip stretch the guest);
  counts are the product. Wall numbers come from `bench_baseline` without
  `ROSX_RAW_CAP`.
- `bench_baseline` records (`benchmarks/bench-*.txt`) need
  `BENCH_RECORD=1`; move each record out before the next run of the same
  arch or it is overwritten.
- The window trap applies: quiet-host gating catches host load, not a host
  boost — check the pure-user `alloc_cached` ≤2048 rows before believing
  any comparison (`docs/architecture/boot-media-and-harness.md`).
