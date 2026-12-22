---
status: open
date: 2026-12-20
revisit-when: a second NIC or a second disk controller is supported, or `iprouterd` is planned
---

## Question
Should a path such as `ethernet/ne2k0` identify a device across restarts?

## Chosen
No. Instance numbers are start-order, lowest free, and reused after a daemon dies. A consumer that needs a specific device passes an explicit path. Default taken so the plan can proceed.

## Alternatives
A device-derived instance name (PCI slot, I/O base) chosen by the daemon through `--name`: stable, but each driver must derive it.

## Consequences
After a restart a path can name a different device. The `ipc` tool shows the owner pid, which changes on restart.
