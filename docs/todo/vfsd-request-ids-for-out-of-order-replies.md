---
priority: normal
date: 2026-12-29
trigger: vfsd is to serve requests concurrently, so that replies can leave out of request order
---

# vfsd: request ids, so replies can arrive out of order

`vfsd` serves one request at a time, so a file in RAM waits behind a disk read. A VFS reply names neither its request nor its file handle (`protocol/vfs/src/wire.rs`): a client can only match replies by order, and concurrent serving would break that.

What a solution has to cover:

- An id in every request, echoed in every reply. Frames are 60 bytes and `MAX_NAME_BYTES` is 57, so an id in the request shortens the longest path. This is a `protocol/vfs` wire change and needs approval.
- `Service::receive` releases the data objects held for a peer when that peer's next request arrives (`usrlib/src/ipc/service.rs`). A client with two reads in flight can lose the first one's data, so that release rule has to change too.
- If a second service needs the same matching, consider solving it once in `usrlib` instead of per protocol.
