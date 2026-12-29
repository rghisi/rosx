---
priority: normal
date: 2026-12-29
trigger: a measurement shows that blocking file reads stall a program that serves several things at once, such as an event-loop server
---

# non-blocking VFS client

Every call in `protocol/vfs/src/client.rs` sends a request and sleeps until the reply comes back, so a single-task event loop cannot react to the network while it reads a file.

A client that sends the request, returns, and collects the reply when a `Selector` wakes needs no wire, `vfsd` or kernel change. What it has to cover:

- One request in flight per channel: `Service::receive` releases the previous reply's data object when the peer's next request arrives.
- One shared channel with a queue of pending requests, since a file handle belongs to the channel that opened it.
- A VFS reply carries no request id, so check that its type fits the request and drop the channel on a mismatch.
- A caller that goes away mid-read: consume the reply, discard the data and close the handle.
- Host tests for the queue, the matching and the cancellation.

It does not make disk reads run in parallel; `vfsd` still serves one request at a time (`docs/todo/vfsd-request-ids-for-out-of-order-replies.md`).
