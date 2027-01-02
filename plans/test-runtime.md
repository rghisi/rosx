# Test runtime — remove the time the integration suites spend waiting

> **Status:** planned (2027-01-01). Written against `main@784b367`. Nothing in this plan is built yet.
> **Origin:** the integration suites dominate the development loop. `plans/integration-speedup-plan.md` brought the `x86_64` suite to 246 s; CI run 53056475577 shows 489 s.
> **Evidence base:** `tests-integration/src/console/io.rs`, `tests-integration/src/output.rs`, `tests-integration/tests/{tcp_http,tcp_listen,tcp_slirp,tcp_load,ipc_bugs,arp_watch}.rs`, CI run 53056475577, a local `x86_64` run with per-test times, `docs/todo/tcpd-reads-ip-config-only-at-bind-time.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.
> **Review scope exception (2027-01-01):** the maintainer explicitly authorized comment `5116876779` to add one `apps/arp` polling-ready announcement and the corresponding test wait. The original no-`apps/` restriction otherwise remains unchanged; no ABI, `system/`, `protocol/*`, `kernel/`, unsafe-count or 486-floor change is authorized.

## Goal

A. Remove the idle waits from the integration suites, starting with the TCP tests.

B. Make a wait that expires visible, so the suite cannot grow slow without notice.

C. Measure the slow `psx` tests and fix what the measurement shows.

No change to the ABI, `system/`, `protocol/*`, `kernel/`, `apps/`, `unsafe` counts or the 486 floor. No test is removed, skipped or loosened.

## Today

### Suite times in CI (run 53056475577)

| Port | Suite | Slowest test files |
|---|---|---|
| `psx` | 884 s | `pipes` 298 s, `psx_returned_apps` 198 s, `cd_rom_flow` 110 s |
| `x86_64` | 489 s | `tcp_http` 135 s, `tcp_listen` 52 s, `ipc_bugs` 42 s, `tcp_slirp` 42 s |
| `x86_64-mmu` | 464 s | not broken down |
| `x86_32` | 459 s | close to `x86_64` |
| `riscv64`, `riscv32` | 37 s, 38 s | |

### Local `x86_64` run (4 cores, QEMU 8.2.2, TCG)

199 cases, 473 s in total, all passed. 183 cases took 5 s or less. Boot to prompt is about 1.3 s, so boot is no longer the main cost. Four TCP cases took 227 s.

### The cause on the TCP cases

- `tcpd` reads the IP configuration when a program binds a port. After a later `ip config`, the first bind answers `NotConfigured` and the second succeeds (`docs/todo/tcpd-reads-ip-config-only-at-bind-time.md`).
- `tcp_http`, `tcp_listen`, `tcp_slirp` and `tcp_load` call `start_tcpd` before `ip config`. `ipc_bugs` does it in the other order to avoid this.
- `ConsoleIo::run_command` drops the result of `wait_until_since`. Its predicate names success only, so a failed command waits its whole budget and is then sent again. The run still passes.
- A probe showed `httpd failed to listen: NotConfigured` on the first start and success on the second, and the whole HTTP flow then took under 5 s.

Measured with `ip config` moved before `start_tcpd`, as a temporary edit:

| Case | Before | After |
|---|---|---|
| `httpd_serves_the_root_the_file_and_a_404` | 64.2 s | 3.7 s |
| `evhttpd_serves_concurrently_and_expires_a_silent_head` | 69.9 s | 10.2 s |
| `tcp_listen_serves_the_forwarded_port_and_frees_it_again` | 52.0 s | 36.7 s (32 s is `LEASE_WAIT`) |
| `tcp_crosses_slirp_to_the_host` | 41.1 s | 10.7 s |
| Total | 227.2 s | 61.3 s |

### Not yet known

- **Unverified:** that no other case wastes an expired budget. M0 settles it.
- **Unverified:** why `pipes`, `psx_returned_apps` and `cd_rom_flow` are slow on `psx`. M3 settles it.
- **Unverified:** that a write through `std::io::stderr()` reaches the terminal from a passing libtest case, while `eprintln!` is captured. M2 settles it with a test run.

## Design

- The tests change, not `tcpd`. The late configuration is a product behaviour with its own todo.
- The harness reports an expired wait and does not fail on it: a lost keystroke can make a resend correct (`docs/decisions/harness-reports-expired-waits.md`).
- A report line has the form `[harness] expired <seconds>s: <command or key>`. It comes from `run_command` and from the acknowledged key resend. The harness writes it straight to standard error, and also appends it to the file named by `ROSX_HARNESS_WAIT_LOG` when that variable is set.
- `cargo xtask test` and `cargo xtask verify` set the variable, empty the file before each port and print its lines after the port's suite, also when the suite fails. In CI the lines appear in the suite log.

## Milestones

### M0 — baseline and audit

Record in the impl log the per-case times of `x86_64` and `psx`, on a quiet host:
`ROSX_ARCH=<port> ROSX_KERNEL_ELF=<absolute path> cargo test --no-fail-fast -p tests-integration -- --test-threads=1 -Zunstable-options --report-time`.
With a temporary, uncommitted log in `run_command` and the key resend, list each expired wait with its test. Add the cases found to M1 or M4.

Gate: both suites pass; the impl log has the times and the list; `git status --short` shows no source change.

### M1 — configure IP before `tcpd` starts

In `tcp_http`, `tcp_listen`, `tcp_slirp` and `tcp_load`, call `start_tcpd` after the `ip config` command. In the same commit, correct the sentence on `tcp_slirp` in `docs/todo/tcpd-reads-ip-config-only-at-bind-time.md`. No assertion depends on the old order.

Gate: the four TCP cases above pass on `x86_64` and `x86_32`, with their times in the impl log; `cargo xtask check` passes.

### M2 — report expired waits

Add the report of the Design section to `tests-integration/src/console/io.rs`, and the variable and the print to `xtask/src/main.rs`. Unit tests: an expired budget gives one line, a met condition gives none.

Gate: `cargo test -p tests-integration --lib` and `cargo test -p xtask` pass; a suite run with one case reverted to the old order prints the line, and the reverted edit is not committed; `cargo xtask check` passes.

### M3 — the slow `psx` tests

Measure each step of `pipes`, `psx_returned_apps` and `cd_rom_flow`. Split each time into waiting, keystroke delivery, disc reads and guest work, and record it. Fix the causes that are in the harness or the tests. For a cause in the product, write a `docs/todo/` file with the numbers and stop for the maintainer.

Gate: the `psx` suite passes, with before and after times in the impl log; `cargo xtask check` passes.

### M4 — the remaining waits

Fix the cases M0 listed that M1 and M3 did not cover. Review fixed sleeps, for example the 5 s delay before the first frame in `arp_watch`: replace a sleep with a wait on guest output where the output names the condition.

Gate: each changed case passes three times in a row; `cargo xtask check` passes.

### V — merge evidence

One `cargo xtask verify` run through the `xtask-verify` skill, on the final head. The `psx` suite run of M3 and an `x86_32` run of the TCP cases cover what a narrower default `verify` would leave out.

## Targets

- `x86_64` suite under 300 s on the M0 host.
- No target for `psx` until M3 has measured it.

## Out of scope

- Running ports in parallel and the choice of ports that `verify` runs: PR #271.
- A change in `tcpd`: `docs/todo/tcpd-reads-ip-config-only-at-bind-time.md`.
- The 32 s lease wait in `tcp_listen`: it is what the case checks.
