---
priority: low
date: 2026-12-24
trigger: a client stuck on a dead server's reply is seen in the field, or the kernel grows a service-death path that can complete the parked receives
---

# Wake a parked receive when its server dies

Parked in `plans/usrlib-ipc-api.md`'s out-of-scope list, first met in M0: the
kernel test `a_parked_client_receive_stays_parked_when_its_server_group_dies`
pins today's behaviour — a server group's death removes the server's mailbox,
and a client receive parked on the client's own mailbox is never completed, so
a client waiting on a reply that can no longer come waits forever. The wake
belongs kernel-side: complete (or error) the receives parked on a connection
whose server is gone, the way the future registry already completes them on
delivery and cancel.
